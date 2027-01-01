// Transque mint-only broker (Cloudflare Worker + one Durable Object).
//
// Purpose: hold the operator's own Mozilla account refresh token server-side
// and mint short-lived Guardian ProxyPasses for authenticated devices, so no
// device ever sees a Mozilla credential. The pass is a general bearer token
// for the Mozilla/Fastly MASQUE proxy; the client uses it only to establish
// its WARP session, then disconnects (see README).
//
// Protocol facts carried over from the verified PoC
// (~/workspace/mozilla-helper-poc/broker/worker.js):
//   - FxA refresh: POST api.accounts.firefox.com/v1/oauth/token, falling
//     through to oauth.accounts.firefox.com/v1/token only on HTTP 406
//     (anti-bot challenge). Client id / scope below are protocol constants.
//   - Guardian mint: GET vpn.mozilla.org/api/v1/fpn/token, Bearer access
//     token; quota in x-quota-limit / x-quota-remaining / x-quota-reset.
//   - Server list: public Remote Settings collection `vpn-serverlist`;
//     records are country -> cities -> servers {hostname, port, quarantined},
//     country may be `locked` (Firefox UI precondition; pass acceptance on
//     locked locations is reported but must be re-verified per country).
//
// Design invariants:
//   - Secrets come from env only (wrangler secret). Device tokens are stored
//     as SHA-256 hashes in env, never in code or storage.
//   - All mutable state (refresh token, cached access token, rate buckets,
//     quota breaker, server-list cache) lives in ONE Durable Object and
//     every mint is serialized through a promise chain, so refresh-token
//     rotation is atomic: a rotated refresh token is persisted in the same
//     storage batch as the new access token, before the pass is returned.
//   - A fresh ProxyPass is minted per request; passes are never cached or
//     shared across devices.
//   - Nothing secret is logged or returned except the pass itself, to the
//     authenticated device that asked for it.
//
// Mock-testable: BrokerCore depends only on injected {storage, fetchFn, now},
// so tests run under plain `node --test` with in-memory fakes (test/).

export interface Env {
  BROKER: DurableObjectNamespace;
  // Secrets (wrangler secret put) — never in wrangler.toml:
  MOZILLA_REFRESH_TOKEN: string;
  /** JSON map: {"<device_id>": "<sha256 hex of device token>", ...} */
  DEVICE_TOKEN_HASHES: string;
  // Plain vars (wrangler.toml [vars]), all optional:
  RATE_PER_MINUTE?: string;
  RATE_PER_HOUR?: string;
  GLOBAL_PER_MINUTE?: string;
  QUOTA_MIN_REMAINING_BYTES?: string;
  QUOTA_MIN_FRACTION?: string;
  SERVERLIST_TTL_SEC?: string;
}

export interface Config {
  ratePerMinute: number;
  ratePerHour: number;
  globalPerMinute: number;
  quotaMinRemainingBytes: number;
  quotaMinFraction: number;
  serverlistTtlSec: number;
}

export function configFromEnv(env: Partial<Env>): Config {
  const num = (v: string | undefined, dflt: number): number => {
    const n = v === undefined ? NaN : Number(v);
    return Number.isFinite(n) && n >= 0 ? n : dflt;
  };
  return {
    ratePerMinute: num(env.RATE_PER_MINUTE, 6),
    ratePerHour: num(env.RATE_PER_HOUR, 30),
    globalPerMinute: num(env.GLOBAL_PER_MINUTE, 60),
    quotaMinRemainingBytes: num(env.QUOTA_MIN_REMAINING_BYTES, 512 * 1024 * 1024),
    quotaMinFraction: num(env.QUOTA_MIN_FRACTION, 0.02),
    serverlistTtlSec: num(env.SERVERLIST_TTL_SEC, 3600),
  };
}

// --- Protocol constants (from PoC; not secrets) -----------------------------
const FXA_CLIENT_ID = "5882386c6d801776"; // Firefox VPN OAuth client
const FXA_SCOPE = "profile https://identity.mozilla.com/apps/vpn";
const FXA_REFRESH_URLS = [
  "https://api.accounts.firefox.com/v1/oauth/token",
  "https://oauth.accounts.firefox.com/v1/token", // 406 fallback
];
const GUARDIAN_URL = "https://vpn.mozilla.org/api/v1/fpn/token";
const SERVERLIST_URL =
  "https://firefox.settings.services.mozilla.com/v1/buckets/main/collections/vpn-serverlist/records";
const FIREFOX_UA =
  "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:158.0) Gecko/20100101 Firefox/158.0";
const ACCESS_TOKEN_SKEW_SEC = 60; // refresh this early
const PASS_TTL_FALLBACK_SEC = 600; // observed pass lifetime ~601s
const SERVERLIST_STALE_MAX_SEC = 24 * 3600; // stale-on-error ceiling

// --- Types -------------------------------------------------------------------
export interface MintResult {
  pass: string;
  host: string;
  port: number;
  country: string;
  locked: boolean;
  expires_at: string; // ISO 8601, from pass JWT exp
}

export class BrokerError extends Error {
  status: number;
  code: string;
  retryAfterSec: number | null;
  constructor(status: number, code: string, message: string, retryAfterSec: number | null = null) {
    super(message);
    this.status = status;
    this.code = code;
    this.retryAfterSec = retryAfterSec;
  }
}

/** Minimal storage contract; Durable Object storage and test Map both fit. */
export interface KvStorage {
  get<T>(key: string): Promise<T | undefined>;
  /** Multi-key put must be atomic (DO storage batch put is). */
  put(entries: Record<string, unknown>): Promise<void>;
}

export type FetchFn = (url: string, init?: RequestInit) => Promise<Response>;

interface ServerRecord {
  code: string;
  name?: string;
  locked?: boolean;
  filter_expression?: string;
  cities?: Array<{
    code?: string;
    servers?: Array<{ hostname: string; port: number; quarantined?: boolean }>;
  }>;
}

interface BreakerState {
  openUntilMs: number;
  reason: string;
  quotaRemaining: number | null;
  quotaLimit: number | null;
}

// --- Small pure helpers (unit-tested) ----------------------------------------
export async function sha256Hex(s: string): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(s));
  return [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, "0")).join("");
}

export function timingSafeEqual(a: string, b: string): boolean {
  if (a.length !== b.length) return false;
  let diff = 0;
  for (let i = 0; i < a.length; i++) diff |= a.charCodeAt(i) ^ b.charCodeAt(i);
  return diff === 0;
}

/** Authenticate a device against env-stored token hashes. Returns device id. */
export async function authenticate(
  deviceId: string | null,
  bearerToken: string | null,
  hashesJson: string | undefined,
): Promise<string | null> {
  if (!deviceId || !bearerToken || !hashesJson) return null;
  let hashes: Record<string, string>;
  try {
    hashes = JSON.parse(hashesJson) as Record<string, string>;
  } catch {
    return null; // misconfigured secret: fail closed
  }
  const expected = hashes[deviceId];
  if (typeof expected !== "string") return null;
  const actual = await sha256Hex(bearerToken);
  return timingSafeEqual(actual, expected.toLowerCase()) ? deviceId : null;
}

export function decodeJwtExp(token: string): number | null {
  const parts = token.split(".");
  if (parts.length !== 3) return null;
  try {
    const b64 = parts[1].replace(/-/g, "+").replace(/_/g, "/");
    const claims = JSON.parse(atob(b64.padEnd(Math.ceil(b64.length / 4) * 4, "="))) as {
      exp?: unknown;
    };
    return typeof claims.exp === "number" ? claims.exp : null;
  } catch {
    return null;
  }
}

/** x-quota-reset has been seen as epoch seconds; tolerate ISO / epoch ms. */
export function parseQuotaResetMs(value: string | null, nowMs: number): number {
  if (!value) return nowMs + 3600_000;
  const n = Number(value);
  if (Number.isFinite(n) && n > 0) {
    if (n > 1e12) return n; // epoch ms
    if (n > 1e9) return n * 1000; // epoch s
    return nowMs + n * 1000; // seconds-from-now
  }
  const parsed = Date.parse(value);
  return Number.isFinite(parsed) ? parsed : nowMs + 3600_000;
}

// Only Mozilla/Fastly MASQUE endpoints are eligible: exactly port 2499 and
// a lowercase single-label host under m1.fastly-masque.net (e.g.
// wsat188.m1.fastly-masque.net). Anything else in the server list — other
// ports, uppercase/multi-label/bare-suffix hosts, lookalike suffixes,
// trailing dots — is skipped, never returned to a device.
const MASQUE_PORT = 2499;
const MASQUE_HOST_RE =
  /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.m1\.fastly-masque\.net$/;

/**
 * Validate + normalize a country to an uppercase alpha-2 code. "REC"
 * (recommended anycast) and every other non-alpha-2 value are rejected:
 * the broker only mints for an explicit country, never anycast.
 */
export function normalizeCountry(country: string): string {
  if (!/^[A-Za-z]{2}$/.test(country)) {
    throw new BrokerError(
      400, "bad_country", "country must be a 2-letter code (REC is not accepted)");
  }
  return country.toUpperCase();
}

function isEligibleServer(
  server: { hostname: string; port: number; quarantined?: boolean },
): boolean {
  return !server.quarantined
    && server.port === MASQUE_PORT
    && typeof server.hostname === "string"
    && MASQUE_HOST_RE.test(server.hostname);
}

/**
 * Pick a server for an alpha-2 country code ("SG", "JP", ...; "REC" and
 * other non-alpha-2 codes are rejected). Skips quarantined and ineligible
 * (non-MASQUE host/port) servers. When a country has several records (US
 * has a current-Firefox record and a catch-all anycast record), prefer
 * the `>= version` record, then unfiltered, then the catch-all.
 * Locked countries are returned with locked=true rather than rejected:
 * pass acceptance there is a client-side fact to verify, and rejecting
 * would make the broker useless for exactly the target regions.
 */
export function selectServer(
  records: ServerRecord[],
  country: string,
): { host: string; port: number; country: string; locked: boolean } {
  const code = normalizeCountry(country);
  const rank = (r: ServerRecord): number => {
    const f = r.filter_expression ?? "";
    if (f.includes(">=")) return 0;
    if (!f) return 1;
    return 2;
  };
  const candidates = records
    .filter((r) => r.code?.toUpperCase() === code)
    .sort((a, b) => rank(a) - rank(b));
  if (candidates.length === 0) {
    throw new BrokerError(422, "unknown_country", `no Mozilla server for country ${code}`);
  }
  for (const record of candidates) {
    for (const city of record.cities ?? []) {
      for (const server of city.servers ?? []) {
        if (!isEligibleServer(server)) continue;
        return {
          host: server.hostname,
          port: server.port,
          country: code,
          locked: Boolean(record.locked),
        };
      }
    }
  }
  throw new BrokerError(422, "country_unavailable", `no eligible server for ${code}`);
}

// --- Core (serialized, storage-backed) ---------------------------------------
export interface BrokerDeps {
  storage: KvStorage;
  fetchFn: FetchFn;
  now: () => number; // ms epoch
  config: Config;
  seedRefreshToken: string; // env secret; adopted on first run / operator rotation
}

export class BrokerCore {
  private deps: BrokerDeps;
  private queue: Promise<unknown> = Promise.resolve();

  constructor(deps: BrokerDeps) {
    this.deps = deps;
  }

  /** Serialize every mint: one refresh, one rotation, exact rate/quota state. */
  mint(deviceId: string, country: string): Promise<MintResult> {
    const run = this.queue.then(() => this.mintLocked(deviceId, country));
    // Keep the chain alive after failures without swallowing the caller's error.
    this.queue = run.catch(() => undefined);
    return run;
  }

  private async mintLocked(deviceId: string, country: string): Promise<MintResult> {
    // Reject REC / non-alpha-2 first: no breaker, rate, or upstream call,
    // and no pass is ever minted for an invalid country.
    const code = normalizeCountry(country);
    await this.checkBreaker();
    await this.consumeRate(deviceId);
    // Server eligibility is also settled before FxA/Guardian minting.
    const server = selectServer(await this.serverList(), code);
    const accessToken = await this.accessToken();
    const pass = await this.mintPass(accessToken);
    const exp = decodeJwtExp(pass);
    const expiresAtMs = exp !== null ? exp * 1000 : this.deps.now() + PASS_TTL_FALLBACK_SEC * 1000;
    return {
      pass,
      host: server.host,
      port: server.port,
      country: server.country,
      locked: server.locked,
      expires_at: new Date(expiresAtMs).toISOString(),
    };
  }

  // Rate limit: sliding windows per device + global, persisted in DO storage.
  private async consumeRate(deviceId: string): Promise<void> {
    const { config, storage, now } = this.deps;
    const nowMs = now();
    const deviceKey = `rate:${deviceId}`;
    const globalKey = "rate:__global__";
    const prune = (ts: number[] | undefined, windowMs: number): number[] =>
      (ts ?? []).filter((t) => nowMs - t < windowMs);
    const deviceHour = prune(await storage.get<number[]>(deviceKey), 3600_000);
    const deviceMinute = prune(deviceHour, 60_000);
    const globalMinute = prune(await storage.get<number[]>(globalKey), 60_000);
    const retryAfter = (ts: number[], windowMs: number): number =>
      Math.max(1, Math.ceil((ts[0] + windowMs - nowMs) / 1000));
    if (deviceMinute.length >= config.ratePerMinute) {
      throw new BrokerError(429, "rate_limited", "device rate limit (per minute)", retryAfter(deviceMinute, 60_000));
    }
    if (deviceHour.length >= config.ratePerHour) {
      throw new BrokerError(429, "rate_limited", "device rate limit (per hour)", retryAfter(deviceHour, 3600_000));
    }
    if (globalMinute.length >= config.globalPerMinute) {
      throw new BrokerError(429, "rate_limited", "global rate limit (per minute)", retryAfter(globalMinute, 60_000));
    }
    // Record before going upstream: failed mints still count against abuse.
    await storage.put({
      [deviceKey]: [...deviceHour, nowMs],
      [globalKey]: [...globalMinute, nowMs],
    });
  }

  // Quota circuit breaker: stop minting before the account quota is drained.
  private async checkBreaker(): Promise<void> {
    const breaker = await this.deps.storage.get<BreakerState>("breaker");
    if (breaker && breaker.openUntilMs > this.deps.now()) {
      throw new BrokerError(
        503,
        "quota_exhausted",
        `quota circuit breaker open (${breaker.reason})`,
        Math.ceil((breaker.openUntilMs - this.deps.now()) / 1000),
      );
    }
  }

  private async tripBreaker(reason: string, resetHeader: string | null,
                            remaining: number | null, limit: number | null): Promise<void> {
    const state: BreakerState = {
      openUntilMs: parseQuotaResetMs(resetHeader, this.deps.now()),
      reason,
      quotaRemaining: remaining,
      quotaLimit: limit,
    };
    await this.deps.storage.put({ breaker: state });
  }

  // Remote Settings server list, cached in DO storage, stale-on-error.
  private async serverList(): Promise<ServerRecord[]> {
    const { storage, fetchFn, now, config } = this.deps;
    const cached = await storage.get<{ fetchedAtMs: number; records: ServerRecord[] }>("serverlist");
    if (cached && now() - cached.fetchedAtMs < config.serverlistTtlSec * 1000) {
      return cached.records;
    }
    try {
      const resp = await fetchFn(SERVERLIST_URL, {
        headers: { "user-agent": FIREFOX_UA, accept: "application/json" },
      });
      if (resp.status !== 200) throw new Error(`serverlist HTTP ${resp.status}`);
      const body = (await resp.json()) as { data?: ServerRecord[] };
      if (!Array.isArray(body.data) || body.data.length === 0) {
        throw new Error("serverlist empty");
      }
      await storage.put({ serverlist: { fetchedAtMs: now(), records: body.data } });
      return body.data;
    } catch (e) {
      if (cached && now() - cached.fetchedAtMs < SERVERLIST_STALE_MAX_SEC * 1000) {
        return cached.records; // stale beats down
      }
      throw new BrokerError(502, "serverlist_unavailable", `server list fetch failed: ${String(e)}`);
    }
  }

  // FxA access token: cached until near expiry; refresh serialized by mint().
  private async accessToken(): Promise<string> {
    const { storage, now } = this.deps;
    const cached = await storage.get<{ token: string; expiresAtMs: number }>("access_token");
    if (cached && cached.expiresAtMs - now() > ACCESS_TOKEN_SKEW_SEC * 1000) {
      return cached.token;
    }
    return this.refreshAccessToken();
  }

  private async refreshAccessToken(): Promise<string> {
    const { storage, fetchFn, now, seedRefreshToken } = this.deps;
    if (!seedRefreshToken) {
      throw new BrokerError(500, "not_configured", "MOZILLA_REFRESH_TOKEN secret not set");
    }
    // Seed adoption: first run stores the env token. If the operator later
    // rotates the secret (new seed hash), the env value wins over storage,
    // which is the recovery path after a revoked/rotated-away token.
    const seedHash = await sha256Hex(seedRefreshToken);
    const storedSeedHash = await storage.get<string>("seed_hash");
    const storedRefresh = await storage.get<string>("refresh_token");
    const refreshToken =
      storedRefresh && storedSeedHash === seedHash ? storedRefresh : seedRefreshToken;

    let lastStatus = 0;
    for (const url of FXA_REFRESH_URLS) {
      const resp = await fetchFn(url, {
        method: "POST",
        headers: { "content-type": "application/json", "user-agent": FIREFOX_UA, accept: "*/*" },
        body: JSON.stringify({
          client_id: FXA_CLIENT_ID,
          grant_type: "refresh_token",
          refresh_token: refreshToken,
          scope: FXA_SCOPE,
        }),
      });
      lastStatus = resp.status;
      if (resp.status === 200) {
        const tok = (await resp.json()) as {
          access_token?: string;
          refresh_token?: string;
          expires_in?: number;
        };
        if (!tok.access_token) break;
        // Atomic rotation: rotated refresh token (or the unchanged one),
        // new access token, and seed hash land in ONE storage batch,
        // before any pass is minted or returned. A crash after this point
        // cannot strand us with a spent refresh token.
        await storage.put({
          refresh_token: tok.refresh_token ?? refreshToken,
          seed_hash: seedHash,
          access_token: {
            token: tok.access_token,
            expiresAtMs: now() + (tok.expires_in ?? 3600) * 1000,
          },
        });
        return tok.access_token;
      }
      if (resp.status !== 406) break; // only the anti-bot challenge falls through
    }
    // Do not echo FxA bodies (may carry account-identifying text).
    throw new BrokerError(502, "upstream_auth_failed", `FxA refresh failed (HTTP ${lastStatus})`);
  }

  // Guardian ProxyPass mint + quota accounting.
  private async mintPass(accessToken: string): Promise<string> {
    const { fetchFn, config } = this.deps;
    const resp = await fetchFn(GUARDIAN_URL, {
      headers: {
        authorization: `Bearer ${accessToken}`,
        "content-type": "application/json",
        "cache-control": "max-age=0",
        "user-agent": FIREFOX_UA,
        accept: "*/*",
      },
    });
    const numHeader = (name: string): number | null => {
      const v = resp.headers.get(name);
      const n = v === null ? NaN : Number(v);
      return Number.isFinite(n) ? n : null;
    };
    const limit = numHeader("x-quota-limit");
    const remaining = numHeader("x-quota-remaining");
    const reset = resp.headers.get("x-quota-reset");

    if (resp.status !== 200) {
      if (resp.status === 429 || (remaining !== null && remaining <= 0)) {
        await this.tripBreaker(`guardian HTTP ${resp.status}`, reset, remaining, limit);
        throw new BrokerError(503, "quota_exhausted", "Guardian quota exhausted",
          Math.ceil((parseQuotaResetMs(reset, this.deps.now()) - this.deps.now()) / 1000));
      }
      throw new BrokerError(502, "upstream_mint_failed", `Guardian mint failed (HTTP ${resp.status})`);
    }
    const body = (await resp.json()) as { token?: string };
    if (!body.token) {
      throw new BrokerError(502, "upstream_mint_failed", "Guardian returned no pass");
    }
    // Trip the breaker for FUTURE mints if this one nearly drained quota;
    // the pass just minted is still returned to its device.
    if (remaining !== null &&
        (remaining <= config.quotaMinRemainingBytes ||
         (limit !== null && limit > 0 && remaining / limit <= config.quotaMinFraction))) {
      await this.tripBreaker("quota nearly exhausted", reset, remaining, limit);
    }
    return body.token;
  }
}

// --- Durable Object shell ------------------------------------------------------
export class BrokerDO {
  private core: BrokerCore;

  constructor(state: DurableObjectState, env: Env) {
    const storage: KvStorage = {
      get: <T>(key: string) => state.storage.get<T>(key),
      put: (entries) => state.storage.put(entries),
    };
    this.core = new BrokerCore({
      storage,
      fetchFn: (url, init) => fetch(url, init),
      now: () => Date.now(),
      config: configFromEnv(env),
      seedRefreshToken: env.MOZILLA_REFRESH_TOKEN ?? "",
    });
  }

  async fetch(request: Request): Promise<Response> {
    try {
      const body = (await request.json()) as { device_id?: string; country?: string };
      if (!body.device_id || !body.country) {
        throw new BrokerError(400, "bad_request", "device_id and country required");
      }
      const result = await this.core.mint(body.device_id, body.country);
      return jsonResponse(result, 200);
    } catch (e) {
      return errorResponse(e);
    }
  }
}

// --- Worker front door: auth + routing only, no state -------------------------
function jsonResponse(obj: unknown, status: number, extraHeaders: Record<string, string> = {}): Response {
  return new Response(JSON.stringify(obj), {
    status,
    headers: { "content-type": "application/json", "cache-control": "no-store", ...extraHeaders },
  });
}

function errorResponse(e: unknown): Response {
  if (e instanceof BrokerError) {
    const headers: Record<string, string> = {};
    if (e.retryAfterSec !== null) headers["retry-after"] = String(e.retryAfterSec);
    return jsonResponse({ error: e.code, message: e.message }, e.status, headers);
  }
  return jsonResponse({ error: "internal", message: "internal error" }, 500);
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const url = new URL(request.url);
    if (url.pathname === "/healthz" && request.method === "GET") {
      return jsonResponse({ ok: true }, 200);
    }
    if (url.pathname !== "/mint" || request.method !== "POST") {
      return jsonResponse({ error: "not_found", message: "POST /mint only" }, 404);
    }
    const auth = request.headers.get("authorization") ?? "";
    const bearer = auth.startsWith("Bearer ") ? auth.slice("Bearer ".length) : null;
    const deviceId = await authenticate(
      request.headers.get("x-device-id"), bearer, env.DEVICE_TOKEN_HASHES);
    if (!deviceId) {
      return jsonResponse({ error: "unauthorized", message: "bad device id or token" }, 401);
    }
    let country: unknown;
    try {
      const text = await request.text();
      if (text.length > 1024) throw new Error("body too large");
      country = (JSON.parse(text) as { country?: unknown }).country;
    } catch {
      return jsonResponse({ error: "bad_request", message: "JSON body {country} required" }, 400);
    }
    if (typeof country !== "string") {
      return jsonResponse({ error: "bad_request", message: "country must be a string" }, 400);
    }
    try {
      normalizeCountry(country); // REC / non-alpha-2 never reaches the DO
    } catch (e) {
      return errorResponse(e);
    }
    const stub = env.BROKER.get(env.BROKER.idFromName("broker")); // singleton
    return stub.fetch("https://broker.internal/mint", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ device_id: deviceId, country }),
    });
  },
};
