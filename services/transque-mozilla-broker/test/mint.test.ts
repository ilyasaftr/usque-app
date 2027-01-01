// Mock tests: plain `node --test` (Node >= 22 strips types). No network,
// no wrangler, no real tokens. Run: npm test
import { test } from "node:test";
import assert from "node:assert/strict";
import {
  BrokerCore, BrokerError, authenticate, configFromEnv, selectServer, sha256Hex,
  type FetchFn, type KvStorage,
} from "../src/index.ts";

const NOW = 1_800_000_000_000;
const passJwt = (expSec: number): string => {
  const b64 = (o: unknown) => Buffer.from(JSON.stringify(o)).toString("base64url");
  return `${b64({ alg: "none" })}.${b64({ exp: expSec, nbf: expSec - 601 })}.sig`;
};

function mapStorage(): KvStorage & { map: Map<string, unknown> } {
  const map = new Map<string, unknown>();
  return {
    map,
    get: async <T>(k: string) => map.get(k) as T | undefined,
    put: async (entries) => { for (const [k, v] of Object.entries(entries)) map.set(k, v); },
  };
}

const SERVERLIST = {
  data: [
    { code: "SG", locked: true, cities: [{ servers: [{ hostname: "sg.example.net", port: 2499 }] }] },
    { code: "MY", locked: true, cities: [{ servers: [{ hostname: "my.example.net", port: 2499, quarantined: true }] }] },
    { code: "US", locked: false, filter_expression: 'env.version|versionCompare("151.0a1") < 0',
      cities: [{ servers: [{ hostname: "p.example.net", port: 2499 }] }] },
    { code: "US", locked: false, filter_expression: 'env.version|versionCompare("151.0a1") >= 0',
      cities: [{ servers: [{ hostname: "us.example.net", port: 2499 }] }] },
  ],
};

interface MockOpts {
  quotaRemaining?: string;
  rotateTo?: string;
  refreshStatus?: number;
}

function mockFetch(opts: MockOpts = {}): FetchFn & { calls: string[] } {
  const calls: string[] = [];
  const fn = (async (url: string) => {
    calls.push(url);
    if (url.includes("settings.services.mozilla.com")) return Response.json(SERVERLIST);
    if (url.includes("accounts.firefox.com")) {
      if (opts.refreshStatus) return new Response("{}", { status: opts.refreshStatus });
      return Response.json({
        access_token: "access-1", expires_in: 3600,
        ...(opts.rotateTo ? { refresh_token: opts.rotateTo } : {}),
      });
    }
    if (url.includes("vpn.mozilla.org")) {
      return Response.json(
        { token: passJwt(NOW / 1000 + 601) },
        { headers: {
          "x-quota-limit": String(50 * 1024 ** 3),
          "x-quota-remaining": opts.quotaRemaining ?? String(49 * 1024 ** 3),
          "x-quota-reset": String(NOW / 1000 + 30 * 86400),
        } },
      );
    }
    throw new Error(`unexpected fetch ${url}`);
  }) as FetchFn & { calls: string[] };
  fn.calls = calls;
  return fn;
}

function core(fetchFn: FetchFn, storage = mapStorage(), config = configFromEnv({})) {
  return {
    storage,
    broker: new BrokerCore({
      storage, fetchFn, now: () => NOW, config, seedRefreshToken: "seed-refresh",
    }),
  };
}

test("happy path: mint returns pass/host/port/country/expires_at, locked flagged", async () => {
  const { broker } = core(mockFetch());
  const r = await broker.mint("dev1", "sg");
  assert.equal(r.host, "sg.example.net");
  assert.equal(r.port, 2499);
  assert.equal(r.country, "SG");
  assert.equal(r.locked, true);
  assert.equal(r.expires_at, new Date(NOW + 601_000).toISOString());
  assert.ok(r.pass.length > 10);
});

test("rotation persisted atomically; second mint reuses cached access token", async () => {
  const fetchFn = mockFetch({ rotateTo: "rotated-refresh" });
  const { broker, storage } = core(fetchFn);
  await broker.mint("dev1", "SG");
  assert.equal(storage.map.get("refresh_token"), "rotated-refresh");
  await broker.mint("dev1", "US");
  assert.equal(fetchFn.calls.filter((u) => u.includes("accounts.firefox.com")).length, 1);
  assert.equal(fetchFn.calls.filter((u) => u.includes("settings.services")).length, 1);
});

test("concurrent mints serialize: single FxA refresh", async () => {
  const fetchFn = mockFetch({ rotateTo: "rotated-refresh" });
  const { broker } = core(fetchFn);
  const results = await Promise.all([
    broker.mint("dev1", "SG"), broker.mint("dev2", "US"), broker.mint("dev3", "SG"),
  ]);
  assert.equal(results.length, 3);
  assert.equal(fetchFn.calls.filter((u) => u.includes("accounts.firefox.com")).length, 1);
});

test("US prefers the >= version record over catch-all anycast", () => {
  assert.equal(selectServer(SERVERLIST.data, "US").host, "us.example.net");
});

test("quarantined-only and unknown countries are 422", async () => {
  const { broker } = core(mockFetch());
  await assert.rejects(broker.mint("dev1", "MY"),
    (e: unknown) => e instanceof BrokerError && e.status === 422);
  await assert.rejects(broker.mint("dev1", "ID"),
    (e: unknown) => e instanceof BrokerError && e.status === 422);
});

test("per-device rate limit returns 429 with retry-after", async () => {
  const config = { ...configFromEnv({}), ratePerMinute: 2 };
  const { broker } = core(mockFetch(), mapStorage(), config);
  await broker.mint("dev1", "SG");
  await broker.mint("dev1", "SG");
  await assert.rejects(broker.mint("dev1", "SG"),
    (e: unknown) => e instanceof BrokerError && e.status === 429 && (e.retryAfterSec ?? 0) > 0);
  await broker.mint("dev2", "SG"); // other device unaffected
});

test("quota circuit breaker: low remaining trips, next mint is 503", async () => {
  const { broker } = core(mockFetch({ quotaRemaining: String(1024) }));
  await broker.mint("dev1", "SG"); // this pass still returned
  await assert.rejects(broker.mint("dev1", "SG"),
    (e: unknown) => e instanceof BrokerError && e.status === 503 && e.code === "quota_exhausted");
});

test("FxA refresh failure is a redacted 502, stored token untouched", async () => {
  const { broker, storage } = core(mockFetch({ refreshStatus: 400 }));
  await assert.rejects(broker.mint("dev1", "SG"),
    (e: unknown) => e instanceof BrokerError && e.status === 502);
  assert.equal(storage.map.get("refresh_token"), undefined);
});

test("device auth: hashed tokens only, fail closed", async () => {
  const hashes = JSON.stringify({ dev1: await sha256Hex("correct-token") });
  assert.equal(await authenticate("dev1", "correct-token", hashes), "dev1");
  assert.equal(await authenticate("dev1", "wrong-token", hashes), null);
  assert.equal(await authenticate("dev2", "correct-token", hashes), null);
  assert.equal(await authenticate("dev1", "correct-token", "not json"), null);
  assert.equal(await authenticate(null, null, hashes), null);
});
