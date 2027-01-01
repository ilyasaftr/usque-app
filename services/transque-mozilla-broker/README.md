# Transque worker-broker (mint-only)

Cloudflare Worker that holds the operator's own Mozilla account refresh
token server-side and mints short-lived Guardian ProxyPasses for
authenticated devices. Devices never see a Mozilla credential; the host
client (app side, outside the engine) gets a ~10-minute pass plus the
Mozilla/Fastly MASQUE proxy host for a country and supplies it to the
engine as a per-attempt grant, used only to establish the WARP session,
then discarded. The engine never calls this Worker and holds no device
token.

Deployed 2027-01-02 at `https://transque-broker.ilyasa.workers.dev`
(version `b8a574aa` at first deploy), one device provisioned, live mints
for SG (locked) and JP verified HTTP 200. Redeploy or teardown only on
Ilyasa's go-ahead. Deployed is not done: TUN-mode end-to-end through the
grant is the target and is not yet proven (proxy-mode JP is).

## API

`POST /mint` — the only operation (plus `GET /healthz`). The caller is the
host client, never the engine.

Headers:

- `X-Device-Id: <device_id>`
- `Authorization: Bearer <device token>` (plaintext token lives only on the
  device; the Worker stores its SHA-256 hash)
- `User-Agent: <app user agent>` — required in practice: Cloudflare
  rejects generic script user agents (observed: Python urllib gets error
  1010, HTTP 403) before the Worker runs

Body: `{"country": "SG"}` — 2-3 letter code from the Mozilla server list
(`REC` = recommended anycast).

200 response:

```json
{
  "pass": "<ProxyPass JWT>",
  "host": "wsat188.m1.fastly-masque.net",
  "port": 2499,
  "country": "SG",
  "locked": true,
  "expires_at": "2027-01-02T01:05:00.000Z"
}
```

`locked: true` means Firefox offers that location only under preconditions;
the broker still returns it. Live mint for locked SG succeeds; pass
acceptance in TUN mode per country is still a device-verification item.

The host client turns a 200 into a grant (`pass`, `host`, `port`,
`country`, `expires_at`) and supplies it to the engine in
`ConnectRequest.mozilla_helper_grant` (fresh grant again on
`RetryRequest`; never reuse one), only when the engine advertises
`Capabilities.mozilla_helper` and the profile selects Smart exit-region
routing for the grant country. Grant-only Smart: there is no manual
Mozilla source, and a mismatched grant is rejected by the engine. On any
mint error the host client supplies no grant and Smart proceeds without
Mozilla. Engine side, the grant hostname is resolved via `RegionDns`
under TUN and the Fastly session is HTTP/2 CONNECT-UDP (ALPN `h2`,
TCP/2499), not HTTP/3; see `docs/TRANSQUE_MOZILLA_HELPER.md`.

Errors are `{error, message}` with `Retry-After` where relevant:
400 bad request/country, 401 bad device id/token, 422 unknown country or
all servers quarantined, 429 rate limited, 502 upstream FxA/Guardian/
server-list failure (bodies never echoed), 503 quota circuit breaker open.

## How it works

- **Worker front door** (`src/index.ts` default export): routing + device
  auth against hashed tokens in env. Stateless.
- **One Durable Object** (`BrokerDO`, singleton via `idFromName("broker")`)
  owns all mutable state and serializes every mint through a promise chain:
  - FxA refresh-token **rotation is atomic**: rotated refresh token, new
    access token, and seed hash are persisted in one DO storage batch
    before any pass is minted. Access token is cached until 60 s before
    expiry, so concurrent mints share one refresh.
  - **Rate limits**: sliding windows per device (default 6/min, 30/hour)
    and global (60/min), persisted in DO storage; failed mints still count.
  - **Quota circuit breaker**: Guardian `x-quota-*` headers are checked on
    every mint. If remaining quota drops to ≤512 MiB or ≤2% of limit, or
    Guardian returns 429 / zero remaining, the breaker opens until
    `x-quota-reset` and mints fail fast with 503 instead of draining the
    account. The pass that trips it is still returned.
  - **Server list**: Mozilla Remote Settings `vpn-serverlist`, cached in
    DO storage (default TTL 1 h), stale-on-error up to 24 h. Quarantined
    servers are skipped; for multi-record countries (US) the current-
    Firefox record wins over the catch-all anycast record.
- **Fresh pass per request**: passes are never cached or shared across
  devices (concurrent-pass invalidation is unproven; per-device minting
  avoids depending on it either way).
- Protocol (FxA endpoints, 406 fallthrough, Guardian URL, client id/scope)
  follows the verified PoC in `~/workspace/mozilla-helper-poc/broker/`.

Serialization note: mints are fully serialized, so throughput is bounded by
upstream latency (~1 req/s worst case). That is deliberate for a personal
broker: exact rate/quota accounting and race-free rotation beat throughput.
Raise `GLOBAL_PER_MINUTE` only with that ceiling in mind.

## Secrets (env only, never in code or wrangler.toml)

```sh
wrangler secret put MOZILLA_REFRESH_TOKEN   # operator's Mozilla refresh token
wrangler secret put DEVICE_TOKEN_HASHES     # JSON map, see below
```

Provision a device: generate a random token on the device, hash it, add
`device_id -> hash` to the JSON, re-put the secret. The plaintext token is
never stored server-side.

```sh
printf %s "$DEVICE_TOKEN" | shasum -a 256   # -> hex for DEVICE_TOKEN_HASHES
# DEVICE_TOKEN_HASHES = {"ilyasa-macbook":"<hex>","ilyasa-iphone":"<hex>"}
```

Revoking a device = remove its entry and re-put the secret.

Seed/rotation semantics: on first run the DO adopts `MOZILLA_REFRESH_TOKEN`
into storage and thereafter persists rotations itself. If the operator
replaces the secret with a new token (different hash), the env value wins
on the next refresh — that is the recovery path after revocation. Do not
re-put the *same* original token expecting a reset; it is indistinguishable
from the seed and storage rotation correctly takes precedence.

## Config vars (wrangler.toml `[vars]`)

`RATE_PER_MINUTE=6`, `RATE_PER_HOUR=30`, `GLOBAL_PER_MINUTE=60`,
`QUOTA_MIN_REMAINING_BYTES=536870912`, `QUOTA_MIN_FRACTION=0.02`,
`SERVERLIST_TTL_SEC=3600`.

## Develop / test

```sh
npm test          # node --test, mocked fetch/storage, no network, 9 tests
npm run typecheck # needs npm install (typescript + workers-types)
npm run dev       # wrangler dev (local; secrets via .dev.vars, never commit)
npm run deploy    # redeploys the live broker; only on Ilyasa's go-ahead
```

`BrokerCore` takes injected `{storage, fetchFn, now, config,
seedRefreshToken}`, so all logic (auth hashing, rate limit, breaker,
rotation, server selection, serialization) is unit-testable without
wrangler or a Durable Object runtime; `BrokerDO` is a thin shell over it.

## Caveats

- The pass is a general bearer token for the Mozilla proxy, not bound to
  WARP destinations; the destination-locked relay variant is the robust
  form if this ever serves anyone beyond the operator's own devices.
- Mozilla account quota (observed 50 GiB) is shared by every device using
  this broker; the breaker protects it but cannot create more.
- Locked-country pass acceptance in TUN mode and concurrent-pass behavior
  remain device-verification items, not settled by this code. TUN is the
  target mode; proxy-mode success does not settle them.
- Tailscale coexistence is unsupported for the TUN helper: disconnect
  Tailscale before TUN use/testing. Its DNS/routes interact with the
  physical-DNS path the engine's `RegionDns` resolution depends on.

## Operations

Design, security model, branch discipline and the Mac TUN live test live in
`docs/TRANSQUE_MOZILLA_HELPER.md`. This section is the day-to-day runbook.

- **Deploy**: already deployed (see top). `npm run deploy` (wrangler)
  redeploys the live broker, only on Ilyasa's go-ahead, and only with the
  Namespace CI gate green on that head plus `npm test` passing. Prefer a
  custom domain route over `workers.dev` (see commented `routes` in
  `wrangler.toml`); the broker host is the host clients' TLS trust anchor.
  After any redeploy, `GET /healthz` must answer and a mint with a bogus
  device token (and an app `User-Agent`) must return 401 before real
  devices rely on it.
- **Secrets**: `MOZILLA_REFRESH_TOKEN` and `DEVICE_TOKEN_HASHES` via
  `wrangler secret put` only (see Secrets above). Never commit `.dev.vars`,
  never put a secret in `wrangler.toml`, never log a pass or device token.
- **Provision / revoke a device**: generate the token on the device, add
  `device_id -> sha256 hex` to `DEVICE_TOKEN_HASHES`, re-put the secret.
  Revoke by removing the entry and re-putting. Removing every entry is the
  kill switch: all mints refuse with 401, host clients supply no grant,
  Smart has no Mozilla source and falls through to other sources,
  established WARP sessions are unaffected (the broker is setup-only).
- **Quota**: Guardian quota is 50 GiB/month shared by all devices. The
  circuit breaker opens at 512 MiB or 2% remaining (503 until
  `x-quota-reset`). Setup traffic is KBs per connect, so quota pressure
  means abuse or a client retry loop: check mint counts by device, tighten
  `RATE_PER_MINUTE` / `RATE_PER_HOUR` / `GLOBAL_PER_MINUTE` in
  `wrangler.toml` `[vars]` and redeploy, then kill switch, then rotate
  device tokens and the Mozilla credential.
- **Refresh-token trouble**: rotations persist in the Durable Object; see
  seed/rotation semantics above. Recovery after revocation is re-putting a
  *new* `MOZILLA_REFRESH_TOKEN` secret, which wins on the next refresh.
  Persistent 502s with healthy FxA usually mean the stored rotation is
  dead: re-login server-side, put the fresh refresh token, retry one mint.
- **Rate-limit tuning**: mints are serialized through one Durable Object
  (~1 req/s worst case upstream-bound). Defaults (6/min, 30/hour per
  device, 60/min global) fit personal use; raise only with the
  serialization ceiling in mind.
- **Monitoring**: counts only (mints issued/refused by country and reason
  class, upstream status codes). Alert on 502/503 spikes and on quota
  breaker opening. Retain no pass material and no device tokens in logs.
- **Teardown**: kill switch first (empty `DEVICE_TOKEN_HASHES`), confirm
  clients degrade to other sources, then `wrangler delete`. Deleting the
  Worker also deletes the Durable Object state, including the stored
  rotated refresh token; re-deploying later needs a fresh
  `MOZILLA_REFRESH_TOKEN` secret.
- **Tests before any deploy**: `npm test` (mocked fetch/storage, no
  network) must pass; `npm run typecheck` after `npm install`; and the
  Namespace CI gate must be green on the head being deployed. Local tests
  alone are not the gate.
