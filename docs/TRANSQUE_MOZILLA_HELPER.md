# Transque Mozilla helper

> Fork-only document. It does not exist upstream and must never be proposed
> upstream as-is (see "Branch discipline").

The Mozilla helper is a temporary setup server for the WARP exit region, like
the built-in IPv6, Proton VPN and VPN Gate sources. It opens the WARP
connection through Mozilla VPN's relay network (operated by Fastly) so
Cloudflare assigns an exit in the chosen country, then disconnects. After
setup, traffic goes directly from this device to Cloudflare WARP; Mozilla,
Fastly and the Transque broker carry no user traffic.

Unlike the other sources, the helper needs no account on this device. A small
broker service (`services/transque-mozilla-broker/`, a mint-only Cloudflare
Worker) holds the operator's Mozilla account server-side and mints a
short-lived Guardian ProxyPass for each setup attempt. The device presents
only its own per-device bearer token to the broker; it never sees a Mozilla
or Firefox credential and asks the user for none.

## How it works

1. The user picks a country; the engine resolves the concrete WARP peer
   endpoint(s) first (same endpoint race as other helpers; the peer is known
   before any pass is requested).
2. The engine asks the broker (`POST /mint`, device id + bearer token,
   body `{"country": "SG"}`) for a pass for that country. See the broker
   README for the exact API, error codes and rate limits.
3. The broker validates the device token (SHA-256 hash compared server-side),
   applies per-device and global rate limits and the quota circuit breaker,
   then mints a fresh Guardian ProxyPass from its server-side Mozilla account
   (FxA refresh, then Guardian mint; pass lifetime observed live: 601 s,
   quota 50 GiB/month). Passes are never cached or shared across devices.
   It returns the pass plus the Mozilla/Fastly MASQUE proxy host and port
   for the country, whether the location is `locked`, and `expires_at`.
4. The engine opens an HTTP/3 CONNECT-UDP tunnel (RFC 9298) to that Fastly
   relay, destination-locked in the engine to the one WARP peer from step 1.
   This is a tunnel-style helper inside the engine (like the WireGuard
   helper's `InternalNetwork`), not a SOCKS5 profile: a localhost SOCKS5
   sidecar cannot work under macOS TUN because the agent's PF block-all is
   installed before helper setup and grants no egress to localhost helpers
   (proven 2027-01-02; the stock manual SOCKS5 helper fails
   `helper_unavailable` in TUN mode).
5. The initial QUIC/MASQUE handshake to WARP runs through CONNECT-UDP. Once
   Cloudflare has assigned the exit, the same QUIC connection migrates to
   the physical network (path migration), the CONNECT-UDP session is
   destroyed, the pass is discarded, and the engine verifies the exit
   country through the tunnel (`/cdn-cgi/trace`, existing
   `exit_region/check.rs` flow). Wrong country follows the existing
   Smart/manual retry semantics; never a silent local-WARP fallback.
6. Steady state is ordinary direct WARP. The helper is gone; killing the
   broker or exhausting Mozilla quota cannot affect an established session.

```
device engine --(1) POST /mint: country + device token--> broker (Worker)
              <-(2) ProxyPass + relay host:port-----------  | FxA refresh
                                                              | Guardian mint
device engine --(3) H3 CONNECT-UDP, dest = WARP peer-----> Fastly/Mozilla relay
              --(4) QUIC Initial ... MASQUE setup -------> Cloudflare WARP (via relay)
              --(5) QUIC path migration, direct ---------> Cloudflare WARP
              --(6) trace check: loc=<country> warp=on      relay + pass destroyed
```

Live-proven facts (PoC 2027-01-01/02, so staleness is visible): Fastly
accepts CONNECT-UDP to `162.159.198.2:443` (SG and JP, QUIC reply, no
`destination_ip_prohibited`); locked country SG exits `loc=SG`;
Worker-egress mint works; two distinct passes used concurrently from one IP
without invalidation; proxy-first migration persistence proven (`loc=JP`
after the helper was killed). Not yet proven: multi-IP concurrent pass use;
TUN-mode end-to-end (that is what this fork implements); long-term
quota/terms posture; locked-country pass acceptance per country.

## The pass, and its limits

The broker returns a raw Guardian ProxyPass. That is the simplest form and
the one implemented today, with a known limit: a ProxyPass is a general
bearer credential for Mozilla's relay, not bound to WARP destinations.
Anyone extracting it (logs, memory, a modified client) can spend the
operator's quota to arbitrary destinations until it expires (~10 minutes).
That is acceptable only for the operator's own devices; it is not viable
for any public distribution.

The robust variant, required before this ever serves anyone else, is a
destination-locked relay: a relay the operator controls terminates the
setup session and forwards only UDP to the bound WARP peer, and the pass
never reaches the client. Cost: the relay becomes a data-plane hop for
setup datagrams only (small, seconds-long) and must itself enforce the
peer lock.

Either way, these rules hold in the engine:

- The CONNECT-UDP target is checked against the endpoint the race actually
  selected; a mismatch aborts before any datagram (engine-side peer lock).
- A pass is single-attempt: discarded after one setup attempt, success or
  failure. Retries mint a fresh pass.
- Pass material is never persisted to disk, never in telemetry, and never
  in a profile/config export (same rule upstream already applies: a
  credential-bearing selection never enters telemetry or a persisted
  profile). It is redacted in `Debug` output and error strings.

## Branch discipline (maintainer)

- Fork: `ilyasaftr/usque-app`. All Transque work lives on branch `transque`.
- `transque` is never merged into `main`, and `main` is never merged into
  `transque`. `main` in the fork is a pristine mirror of upstream
  (`GeorgeXie2333/usque-app`) kept only as a rebase base and diff reference.
  No PRs from `transque` to upstream; upstream issue #248 (user-account
  Firefox helper) is a different design and gets no comment from this work.
- Keep the fork delta minimal and enumerable: new module(s) under
  `crates/usque-transport/src/exit_region/` (e.g. `mozilla.rs`), one new
  `Helper` variant in `relay.rs`, additive proto fields only,
  `services/transque-mozilla-broker/`, this doc, and tests. Every upstream
  file touched is listed with one line each: file, why, rebase risk. If a
  change cannot be expressed additively, stop and redesign; do not fork-edit
  shared logic (race, check, Smart round, agent policy) to special-case
  Mozilla.
- Feature-gate the helper (Cargo feature, off in any upstream-shaped build)
  so a rebase that drops the gate fails loudly at compile time.
- Commits on `transque`: conventional titles, fork-only scope prefix
  (e.g. `feat(transque): ...`) so `git log upstream/main..transque` reads
  as the complete delta. No squash-merge of upstream into the branch, ever.

## Rebasing onto upstream (maintainer)

1. `git fetch upstream`; note the new `upstream/main` head; read upstream
   commits touching the delta files (`exit_region/`, `relay.rs`,
   `smart.rs`, `socket.rs` egress leases, `proto/usque/v1/control.proto`,
   macOS agent `firewall.rs`/`transaction.rs`) before rebasing.
2. `git checkout transque && git rebase upstream/main`. Resolve conflicts
   only inside delta files; a conflict in shared logic means upstream moved
   the seam: adapt the Mozilla module to the new seam, never revert
   upstream's change to keep ours.
3. Proto: additive fields only, never renumber; regenerate and check the
   GUI/engine schema version handling still accepts the previous build.
4. Run the broker test suite (`services/transque-mozilla-broker/`,
   `npm test`), the mock-Fastly engine suite, and upstream's `exit_region`
   tests unchanged; a rebase is not done on compile alone.
5. Force-push `transque` only (it is a rebased branch by design); never
   force-push `main`. Tag the pre-rebase head
   (`transque-pre-rebase-<date>`) until the Mac TUN live test below passes
   on the rebased build.
6. Cadence: rebase on upstream releases and on any upstream change to the
   exit-region seam; do not let the branch drift more than one upstream
   release.

## Security and abuse

| Threat | Mitigation | Residual |
|---|---|---|
| Pass extraction, quota theft, arbitrary relay use | Short expiry (~601 s), single-attempt discard, engine peer lock, no persistence/logging of pass material | Raw pass remains bearer-risk; operator's own devices only. Destination-locked relay required before sharing |
| Broker as open mint (anyone who finds the Worker URL mints passes) | Per-device bearer token, hashes only server-side; per-device (6/min, 30/hour) and global (60/min) rate limits; failed mints count; generic errors, upstream bodies never echoed | A holder of a valid device token can still burn quota slowly; quota exhaustion means helper unavailable, never a breach of user traffic |
| Quota exhaustion draining the account | Circuit breaker: at 512 MiB or 2% remaining, or Guardian 429/zero remaining, mints fail fast with 503 until quota reset | Breaker protects the account; it cannot create quota |
| SSRF / relay abuse via crafted peer | Engine peer lock to the race-selected WARP endpoint; broker takes only a country code, never a destination | Endpoint set must track upstream presets |
| Replay of a pass | Short expiry, single-attempt discard in the engine | Within its lifetime a captured pass is replayable; see bearer-risk row |
| MITM broker to engine | HTTPS to the broker host; device token only over TLS; fail closed on any broker error | Broker host/TLS is the trust anchor; prefer a custom domain over `workers.dev` |
| Helper leaks user traffic or DNS | Helper carries only MASQUE setup datagrams to the WARP peer; PF block-all stays up during setup; agent grants exact egress only to relay and WARP peer | Setup metadata (country, timing, relay IP) is visible to Fastly/Mozilla and the broker |
| Wrong-country / silent fallback | Existing trace check; failure is terminal for the attempt with a typed `RegionError`, never local WARP | None known |
| Mozilla terms / account risk | Operator's own account, server-side only; volume is setup-only (KBs per connect) against a 50 GiB quota; no credential sharing; kill switch below | Existential and unmitigated by code: Mozilla/Fastly can change Guardian, quota, locked-country or acceptable-use terms, or close the account. The helper then stops working and Smart must degrade to other sources. Public distribution multiplies this risk and needs its own decision |
| Log/telemetry leakage | Pass, device token and relay hostname redacted everywhere; broker errors carry no upstream body | Audit on every rebase |

Privacy, stated exactly: the broker sees country, timing and client IP at
setup; Fastly/Mozilla see setup datagrams to Cloudflare; neither sees user
traffic after migration. No stronger claim is made.

## Operations (maintainer)

Broker deploy, secrets, device provisioning/revocation, config vars and
test commands live in `services/transque-mozilla-broker/README.md`. The
broker is not deployed until the operator says so.

- Kill switch: removing every device entry from `DEVICE_TOKEN_HASHES` (or
  deleting the Worker) refuses all mints; the client shows the helper
  unavailable and Smart falls through to Proton/VPN Gate/preset. A
  client-side feature flag hiding the source must also fully disable it.
  Either alone is sufficient.
- Quota watch: 50 GiB/month, reset from Guardian `x-quota-*` headers.
  Setup-only traffic should be orders of magnitude below quota; a spike
  means abuse or a retry loop. Response: tighten rate limits, then kill
  switch, then rotate device tokens and the Mozilla credential.
- Refresh-token rotation: the broker's Durable Object persists FxA
  rotation atomically (see broker README for seed/rotation semantics and
  the recovery path). Replacing the `MOZILLA_REFRESH_TOKEN` secret with a
  new token wins on the next refresh; clients are unaffected.
- Monitoring: counts only (mints issued/refused by country and reason
  class, upstream status codes). No pass material, no device tokens.
  Client telemetry: helper kind string only (`"mozilla"`), never server,
  account, relay or peer.
- Failure taxonomy: broker 400/401/422/429/502/503 and Guardian
  quota/geo failures map to `HelperUnavailable` (or the closest existing
  `RegionError` variant) with distinct internal reason codes for logs. No
  new user-visible error strings without i18n.
- Versioning: broker API and engine feature gate move together; an old
  engine against a changed broker fails closed with helper unavailable,
  never partial setup.

## Mac TUN live test (manual, the proof that matters)

Preconditions: `transque` build installed; agent service installed;
existing WARP identity/profile present; broker deployed with a provisioned
device token; no other VPN/TUN helper running; record baseline
`curl https://www.cloudflare.com/cdn-cgi/trace` and the current exit.

Stop and record on first failure.

1. Proxy mode first (known-good path): connect with the Mozilla helper,
   country JP. Expect Connected, trace via the local SOCKS proxy
   `loc=JP`. Disconnect.
2. TUN connect, JP: enable TUN, connect with the Mozilla helper, JP.
   Expect PF block-all installed before setup (during Connecting, a
   parallel trace `curl` must fail or hang, never return the local
   country); Connected; system trace `loc=JP`, `warp=on`/`plus`; DNS
   resolves; IPv4 (and IPv6 if enabled) work.
3. Migration persistence: while TUN-connected, disable the broker (kill
   switch). Expect the session unaffected, trace still `loc=JP`, traffic
   flowing. Restore the broker.
4. Locked country: disconnect, reconnect TUN with country SG. Expect
   Connected, trace `loc=SG`.
5. Country switch in place: while connected, change country JP to SG (or
   reverse). Expect rebuild through the helper, new trace country, no
   manual disconnect, no leak during rebuild.
6. Broker down: kill switch on, disconnect, connect TUN with the Mozilla
   helper as the only source. Expect a clean typed failure (helper
   unavailable), no silent local-WARP connection, internet restored per
   the existing retained-protection UX, not a hang.
7. Smart fallthrough: Smart mode, broker down, another source available.
   Expect connect via another source or an honest failure; telemetry kind
   shows the source actually used.
8. Quit/kill safety: quit while TUN-connected (disconnect-before-quit,
   internet restored); reconnect, Force Quit (retained fail-closed
   protection, banner on relaunch, restore works). The fork must not
   regress stock behavior here.
9. Network change: toggle Wi-Fi while connected. Expect existing recovery;
   any re-setup mints a fresh pass (broker log shows a new mint, the old
   pass is never reused).
10. Soak and RAM: 30 min connected TUN, normal use; record app, engine and
    agent RAM against the stock build; no growth trend; broker shows
    exactly one mint per setup attempt, no retry storm.
11. Logs audit: export diagnostics; search for pass, token and relay
    hostname. Expect zero hits.

Pass bar: steps 2 to 4 and 6 are the fork's reason to exist; all must pass
on the rebased build before `transque` is called working. Record build
commit, broker version, trace outputs and timings in
`docs/TRANSQUE_MOZILLA_HELPER_VALIDATION.md`, following the upstream
`*_VALIDATION.md` habit.

## Open questions

- Multi-IP concurrent pass use (same-IP proven; one account serving many
  devices is the unproven step). The broker mints a fresh pass per request
  and never shares one, so it does not depend on the answer either way.
- Destination-locked relay versus raw pass: blocks any sharing beyond the
  operator's own devices.
- Locked-country pass acceptance per country (SG is the known case).
- Guardian geo behavior from Worker egress over time; locked-country list
  changes.
- Whether Smart should prefer Mozilla over Proton/VPN Gate (latency,
  reliability, quota cost per attempt): measure, do not guess.
- Upstream posture: none. This stays fork-only; do not open upstream PRs
  from `transque`.
