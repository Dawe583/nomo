# Companion API inventory

Status: source-backed inventory, checked against the current checkout on
2026-11-28. This is not paired-device, LAN, TLS or release certification.

## Trust boundaries

`createControlPlaneServer` applies a host gate before routing. When
`NOMO_CONTROL_TOKEN` is configured, a non-loopback request must pass
`authorizedRemote`; that accepts only a bearer matching the host control token
(minimum 32 bytes) and rejects any `Origin` header. Without that token, the
request must satisfy `isLocalRequest`: loopback peer, expected Host, same-origin
Origin if present, and `Sec-Fetch-Site` absent, `same-origin` or `none`.
See `apps/control-plane/api/server.ts:371-386,2415-2433` and
`apps/control-plane/api/auth.ts:5-17`.

The companion layer adds a separate device credential after the host gate.
Pairing stores only a token hash; plaintext is returned once. The default
scope is `companion:read`; `companion:write` is host-opt-in and off by default.
Credentials expire after 15 minutes; a workspace has at most eight active
devices. See `apps/control-plane/api/companion/devices.ts:6-23,45-58` and
`apps/control-plane/api/companion/routes.ts:22-26,106-130`.

## Mounted companion routes

| Route | Authority and behavior | Reused service | Focused evidence |
| --- | --- | --- | --- |
| `POST /api/companion/invitations` | Host-side only: rejects any `Authorization` header. Invitation is one-time and expiring. | `mintInvitation` (`companion/invitations.ts`), route `companion/routes.ts:116-130`. | `companion.test.ts`: invitation expiry, replay, workspace ownership, race and invitation cap. |
| `POST /api/companion/devices` | Pairing operation: invitation required; refuses a full workspace before spending it; returns the device token once. Read scope is default; write scope comes only from host configuration. | `consumeInvitation`, `pairDevice`, `activeDeviceLimitReached` (`companion/invitations.ts`, `companion/devices.ts`), route `companion/routes.ts:133-165`. | `companion.test.ts`: one-time credential, device cap, invitation replay/race and no-self-escalation. |
| `GET /api/companion/diagnostics` | Requires a device token with `companion:read`; returns a bounded projection. | `authenticateDevice`, `companionDiagnostics` (`companion/devices.ts`, `companion/diagnostics.ts`), route `companion/routes.ts:227-231`. | `companion.test.ts`: diagnostics redaction and cross-workspace isolation. |
| `GET /api/companion/operations/:operationId` | Requires a device token with read scope; returns only an operation owned by that device and workspace. | `authenticateDevice`, `readOperation` (`companion/devices.ts`, `companion/operations.ts`), route `companion/routes.ts:168-196`. | `companion.test.ts`: exact status shape, unknown identity, and `envelope.test.ts`: operation ownership. |
| `POST /api/companion/devices/:deviceId/revoke` | Without device `Authorization`, the outer host gate admits the operator path. If a device token is presented, it must have write scope and name itself; it cannot fall back to host authority. | `authenticateDevice`, `revokeDevice` (`companion/devices.ts`), route `companion/routes.ts:198-218`. | `companion.test.ts`: read-only denial, self-only revoke, idempotency and retained outcome. |
| `POST /api/companion/envelope` | Accepts only `void.companion.v1`; the fixed bindings below validate identity and scope per request. Pairing is the only operation without an existing device token and still requires an invitation. | `handleCompanionEnvelopeRequest` and fixed `bindings` (`companion/envelope.ts:362-368,453-465`), mounted by `server.ts:1958-1964`. | `envelope.test.ts`: round trip for every binding, refusal fixtures, pairing replay and operation ownership. |

### Envelope operation bindings

Every operation uses the registered internal path and function in
`companion/envelope.ts:362-368`. The device token proves device/workspace
identity; the registered scope is enforced by the dispatcher. The handshake
reports every selected capability as `pending`, so it grants no execution.

| Operation | Internal path | Bound function and effect |
| --- | --- | --- |
| `capability.handshake` | `GET /api/capabilities` | `handshake`: returns protocol, executor, workspace and device metadata plus pending capability statuses; it does not authorize a capability. |
| `operation.status` | `GET /api/companion/operations/:operationId` | `operationStatus` reads the durable operation and refuses records not owned by the authenticated device. |
| `device.revoke` | `POST /api/companion/devices/:deviceId/revoke` | `deviceRevoke` validates the idempotency binding and calls `revokeDevice`; the granted write scope is an explicit host pairing opt-in. |
| `diagnostics.read` | `GET /api/companion/diagnostics` | `diagnosticsRead` returns the bounded `companionDiagnostics` projection. |
| `device.pair` | `POST /api/companion/devices` | `devicePair` consumes the one-time host invitation and calls `pairDevice`; the returned plaintext token is not persisted or replayed. |

The current envelope bindings are `capability.handshake`, `operation.status`,
`device.revoke`, `diagnostics.read` and `device.pair`. Handshake capability
statuses remain `pending`; the response explicitly lists missing device and
physical-device evidence. This endpoint does not proxy arbitrary Control Plane
paths. The route dispatcher and envelope registry are in
`companion/routes.ts:221-237` and `companion/envelope.ts:362-368`.

Protocol operations without a server binding, including `approval.decide` and
`recovery.apply`, are refused with `403 authorization_denied`. When both claimed
device and workspace IDs are bounded, the refusal echoes them only to let the
client match the response to its request; it does not authenticate the claim,
read a resource or dispatch an operation. Regression coverage confirms no
operation receipt is created, and shared fixture validation accepts the
error-without-receipt denial form.

The TypeScript route suites cover pairing, credential secrecy, scope checks,
cross-workspace refusal, operation ownership, revocation, cross-site refusal,
bounded diagnostics, envelope shape and replay. `scripts/src/companion-fixtures`
and Swift decoder tests validate shared schema shapes. Their fixture metadata
uses `implementation: pending` and `authority: not-granted`; a valid fixture
does not mean the phone can exercise that operation. None of these suites is a
physical-device or real local-network TLS run.

## P04.03 limit audit

Protocol ceilings are not all active runtime features. The live server binds
only handshake, status, diagnostics, pairing and revoke; session, event,
approval and recovery capabilities remain unsupported. The fixture validator
checks their future request/response shapes but does not implement a runtime
executor for them.

### Review findings, sorted by severity

1. **Security issue — fixed:** `apps/control-plane/api/companion/envelope.ts:558-563`
   accepted an `expiresAt` arbitrarily later than the advertised 900-second
   replay window. The root-cause fix rejects windows longer than 900 seconds;
   the live endpoint proves the exact boundary and +1 ms.
2. **Data-loss risk — fixed:** `apps/control-plane/api/companion/idempotency.ts:69-73`
   truncated live retry records at 500, allowing an old key to disappear
   inside its promised 24-hour window. It now preserves all live records and
   `envelope.ts:299-305,355-360` refuses new mutations at capacity before
   revocation or invitation consumption.
3. **Bug — fixed:** `apps/control-plane/api/companion/idempotency.ts:87-91`
   ignored the 24-hour expiry and treated old keys as replay/conflict forever.
   It now treats a key as new at the exact retention deadline and uses the
   pruned live count for capacity decisions.
4. **Architecture/boundary issue — open:**
   `idempotency.ts:78-105` and `devices.ts:100-127,134-136` split the check,
   effect and file replacement across an unlocked read/modify/write;
   `store.ts:62-84` makes each replacement atomic, not the transaction.
   Separate processes sharing `NOMO_DATA_DIR` can race. Same-invitation spend
   is the exception (`invitations.ts:60-69`): its `.spent` marker uses exclusive
   creation. Resolve process ownership or design an atomic durable claim before
   claiming multi-process safety; one-process tests do not cover this case.
5. **Test gap — open:** the Swift client response boundary and XCTest suite
   cannot be verified on this host because XCTest is unavailable under the
   selected Command Line Tools and Xcode is not installed. The affected client
   bound is `apps/apple/CompanionProtocolKit/Tests/CompanionProtocolKitTests/SecurityRegressionTests.swift:110-117`.
6. **False alarm / accepted risk:** `maxMutationsPerDevice` and
   `maxStreamsPerDevice` are not runtime semaphores. Their corresponding
   operations are currently unbound and reported unsupported (`envelope.ts:148-165,395-401`),
   so these values remain ceilings for a future implementation rather than
   active guarantees. A valid event cannot reach the 32 KiB cap because stricter
   field bounds already keep its serialized form smaller; the explicit guard
   remains protection against future schema expansion (`companion-fixtures.mjs:312-329`).

| Limit | Current owner and evidence | Status |
| --- | --- | --- |
| Raw envelope request: 65,536 bytes | `envelope.ts` streams and stops reading after the ceiling; live endpoint test accepts 65,536 and refuses 65,537 bytes. | Enforced. |
| Envelope response: 1 MiB | `envelope.ts` replaces oversized replies with a small refusal; `CompanionHTTPClient` bounds response reads. The Swift boundary test could not run on this host. | Source-backed; Swift verification open. |
| Prompt: 32,000 characters | Shared fixture validator checks 32,000 and 32,001; session mutations have no server binding. | Contract-only, unsupported at runtime. |
| Event page: 1,000 entries / 1 MiB; event: 32 KiB | Shared fixture validator checks 1,000/1,001 and page overflow, and bounds each serialized event. Field limits make the 32 KiB per-event ceiling unreachable for a valid event. No event route is bound. | Contract-only, unsupported at runtime. |
| Replay window: 900 seconds | `envelope.ts` checks `expiresAt - issuedAt`; live endpoint tests accept 900,000 ms and refuse 900,001 ms. | Enforced. |
| Idempotency: 24 hours / 500 records | `idempotency.ts` expires a record at the exact 24-hour boundary, retains all live keys, and refuses a new mutation at 500 before revocation or invitation spend. | Enforced for one server process. |
| Device credential: 900 seconds | `devices.ts` checks expiry against executor time; tests cover one millisecond before and exact expiry. | Enforced. |
| Pairing invitation: 120 seconds / 32 unspent | `invitations.ts` verifies expiry and uses an exclusive `.spent` marker; tests cover expiry boundary, capacity and a same-invitation request race. | Enforced; multi-process same-invitation claim is atomic. |
| Active devices: 8 per workspace | Pairing checks the workspace count before consuming the invitation and again before writing; integration tests cover the eighth and refused ninth device. | Enforced within one process. |
| Mutations / streams per device: 2 each | No current mutation or stream capability is bound beyond self-revoke; the handshake's values are protocol ceilings, not active admission controls. | Unsupported; not enforced. |
| Grant: 300 seconds; recovery plan: 900 seconds | Approval and recovery operations remain unbound and denied; no companion grant/plan executor owns these clocks. | Unsupported; not enforced. |
| Error: 320 characters | Current refusal messages are static and bounded; no active companion path returns a raw provider or executor error. | Enforced by current response construction; future handlers need explicit validation. |

The JSON store's temp-file-plus-rename protects a complete file replacement,
not a read/modify/write transaction across processes. Pair invitation spend has
an exclusive-create marker, but device-count admission and idempotency
check/effect/record do not have a cross-process claim. The integration races
exercise requests handled by one server process only. Running multiple
Control Plane processes against one `NOMO_DATA_DIR` can lose a registry or
idempotency update, exceed the device cap, or dispatch the same logical key
concurrently. The P04.04 storage review confirms this boundary; no lock or
database transaction was added because choosing a process ownership rule or
durable atomic claim remains an architecture/security decision.

## P04.04 idempotency and storage follow-up

### Review findings, highest severity first

1. **P1 architecture/boundary issue with security impact, still open for
   shared-directory multi-process use:** `devices.ts:171-188` replaces the
   device registry after reading a snapshot. Concurrent pairing and revocation
   in separate processes can replace one another's updates and restore a
   revoked credential. `idempotency.ts:78-105` has the same check/effect/record
   gap. This also falls short of the protocol target's durable pre-dispatch
   claim: process loss or a write failure can leave a local effect without its
   idempotency record, and pairing can create an inaccessible credential after
   spending its invitation. Synchronous handlers serialize within one writer
   process, but cross-process use of one `NOMO_DATA_DIR` remains unsupported.
   Resolution requires a single-writer runtime contract or a durable
   transaction/claim; see the implementation-status note in the protocol spec.
2. **P2 security issue, fixed on POSIX; Windows ACL boundary remains open:**
   invitation bearers were also raw file and spent-marker names. Existing
   permissive directories retained their old
   modes because `mkdir(..., 0700)` only sets permissions on creation. Store
   reads and writes now reject non-owner-only parent directories, invitation
   listing and consumption validate both managed directories, and minting
   refuses an unsafe existing path without changing it. The bearer remains in
   the JSON file, whose mode is 0600. Invitations created before this guard
   may have been visible in an unsafe directory; they expire after 120 seconds
   and must not be reused after permissions are repaired. On Windows, bearer
   confidentiality still depends on the preexisting ACL; P04.04 cannot close
   this platform boundary without an ACL verification strategy.
3. **P2 bug, fixed:** the idempotency store used the raw client key as a
   global map key, so a legitimate key from one device or operation could
   conflict with another caller. It now keys records by a SHA-256 digest of
   `(deviceId, workspaceId, operation, idempotencyKey)` in
   `idempotency.ts:44-48,93-124`. Envelope tests verify different devices and
   operations can reuse a key while a different body within the same scope
   remains refused.
4. **P2 data-loss risk, recoverable by host retry:** `devices.ts:174-188`
   persisted revocation before its operation record and skipped the receipt on
   an already-revoked retry. It now writes the derived receipt on every
   successful revoke call while preserving the first timestamp. After this
   failure the retired device cannot retry its envelope; the host revoke route
   is the repair path. A regression test forces the receipt-store write to fail,
   repairs the store, and proves the host retry repairs the operation record.
5. **P3 documentation mismatch, fixed:** the idempotency and envelope comments
   now distinguish digest-recorded/refused pairing retries from response
   replay, and state that a revoked credential fails authentication before
   envelope idempotency lookup. The authorization behavior remains unchanged.
6. **Test gap, partially closed:** tests now cover unsafe POSIX directory
   refusal without chmod and recovery after receipt-write failure. They still
   do not exercise multiple server processes because that deployment mode is
   unsupported and has no transaction/ownership contract.
7. **False alarm / accepted risk:** pairing spends its exclusive invitation
   before writing the device record. A crash or later write error can consume
   one short-lived invitation without creating a device; the host can issue a
   fresh invitation. Persisting the plaintext token for replay would change
   the credential-at-rest security contract.

### Cross-surface findings from the client, transport and ledger review

1. **P1 architecture/boundary issue with security impact, open:** multiple
   Control Plane processes sharing one `NOMO_DATA_DIR` can still race device
   snapshots and idempotency check/effect/record, as described above. No
   supported owner or transaction contract exists, so no speculative lock was
   added.
2. **P1 data-loss risk, fixed within one JSONL module instance:**
   `packages/ledger/src/store.ts` originally kept the append queue inside each
   `jsonlStore()` closure. Two store objects targeting one file could both read
   the same tail and append duplicate sequence numbers, invalidating the signed
   chain. A deterministic regression failed with `expected seq 3, found 2`.
   The queue now lives at module scope and is keyed by the resolved ledger
   filename. `store-group-commit.test.ts` creates two independent stores and
   verifies all 17 entries. Separate worker isolates/processes remain outside
   this guarantee.
   Sources: `packages/ledger/src/store.ts:129-131,170-197,318-320`;
   regression: `packages/ledger/src/store-group-commit.test.ts:100-123`.
3. **P2 security issue, fixed:** the standalone Control Plane used
   `node:http`; a valid host token plus `NOMO_CONTROL_HOST=0.0.0.0` exposed
   bearer-authenticated requests without TLS. `server.ts` now permits only
   `127.0.0.1` or `::1` for that standalone listener and refuses a remote bind.
   Remote serving must terminate TLS in the gateway. `server.test.ts` covers
   valid and invalid bind choices.
   Sources: `apps/control-plane/api/server.ts:2898-2915`,
   `apps/control-plane/api/auth.ts:11-17`; regression:
   `apps/control-plane/api/server.test.ts:34-44`.
4. **P2 security issue, fixed:** pairing accepted a credential receipt whose
   body named device A while the response envelope named device B, and it did
   not require a workspace in the envelope. `CompanionHTTPClient.swift` now
   requires the envelope device to match the issued credential and a bounded
   workspace ID. The regression covers both mismatch and missing scope.
   Source: `apps/apple/CompanionProtocolKit/Sources/CompanionProtocolKit/CompanionHTTPClient.swift:344-355`;
   test: `apps/apple/CompanionProtocolKit/Tests/CompanionProtocolKitTests/EnvelopeAdapterTests.swift`.
5. **P2 security issue, fixed:** `DeviceCredential` redacted textual
   descriptions but synthesized `Mirror` exposed its public token field. Its
   custom mirror now replaces the token with `<redacted>`; the test inspects
   the mirror child directly.
   Source: `apps/apple/CompanionProtocolKit/Sources/CompanionProtocolKit/DeviceCredentialStore.swift:79-90`;
   test: `apps/apple/CompanionProtocolKit/Tests/CompanionProtocolKitTests/PairedDeviceSecurityTests.swift`.
6. **P2 bug, fixed:** synthesized `Decodable` bypassed the validating public
   credential initializer. `init(from:)` now routes decoded values through
   that validator; malformed credential JSON is refused.
   Source: `apps/apple/CompanionProtocolKit/Sources/CompanionProtocolKit/DeviceCredentialStore.swift:46-54`;
   test: `PairedDeviceSecurityTests.swift`.
7. **P2 data-loss risk, fixed:** malformed Keychain bytes previously read as
   `nil`, allowing removal to claim success while bytes remained. The store now
   deletes corrupt data before returning empty, and propagates deletion errors.
   A removal regression checks both the receipt and the bytes.
   Source: `apps/apple/CompanionProtocolKit/Sources/CompanionProtocolKit/DeviceCredentialStore.swift:138-175`;
   test: `apps/apple/CompanionProtocolKit/Tests/CompanionProtocolKitTests/CacheAndRemovalTests.swift`.
8. **P2 security/boundary issue, fixed:** `LocalNetworkIdentity` now rejects
   URL userinfo, query, fragment and paths other than the exact envelope
   endpoint. `PinnedTLSDelegate` refuses HTTP redirects. The redirect test
   exercises the delegate policy; an Apple URLSession runtime redirect test
   remains unavailable here.
   Source: `apps/apple/CompanionProtocolKit/Sources/CompanionProtocolKit/CompanionHTTPClient.swift:20-27,100-108`;
   tests: `PairedDeviceSecurityTests.swift`, `SecurityRegressionTests.swift`.
9. **P2 architecture/boundary issue, open for future event-client wiring:**
   `EventPage` validates items against the scope declared by that same page,
   but cannot compare it with the credential's expected workspace/session.
   No production event-page client exists in this package. Its eventual
   credential-bound decoder must compare expected scope before exposing a
   page; the current data model alone is not that boundary.
   Source: `apps/apple/CompanionProtocolKit/Sources/CompanionProtocolKit/EventModels.swift:106-124,151-155`.
10. **P3 architecture/boundary issue, fixed:** the public handshake decoder
    now requires `LocalNetworkIdentity` and checks both `executorId` and
    `identityKeyId` before returning a handshake.
    Source: `apps/apple/CompanionProtocolKit/Sources/CompanionProtocolKit/ProtocolContractDecoder.swift:28-53`;
    test: `ProtocolContractDecoderTests.swift`.
11. **P3 test gap, open:** Swift source builds and edited tests parse, but
    `swift test --package-path apps/apple/CompanionProtocolKit` cannot resolve
    XCTest under the selected Command Line Tools. `xcodebuild` also requires an
    Xcode installation that is absent. No Swift runtime/device or TLS
    redirect result is claimed.
12. **False alarm / accepted risk:** the Apple request validator checks
    `issuedAt < expiresAt` but not current time. The server independently
    rejects expired/future timestamps and replay windows at
    `envelope.ts:570-573`; the client check does not bypass that control.
    Client source: `apps/apple/CompanionProtocolKit/Sources/CompanionProtocolKit/CompanionHTTPClient.swift:359-366`.

Verification on 2026-11-28: focused Companion tests passed 41/41; full Control
Plane tests passed 313/313 and `pnpm exec tsc -p
apps/control-plane/tsconfig.json` exited 0. Ledger tests passed 155/155 and
`pnpm --filter @nomo/ledger typecheck` exited 0. Proxy tests passed 186/186
and SDK tests 20/20; both package typechecks exited 0. The focused ledger
regression passed after the fix; before it, the test reproduced a broken chain.
`swift build --package-path apps/apple/CompanionProtocolKit` succeeded and
`swiftc -frontend -parse` accepted the edited test sources. XCTest remains
unavailable under the selected Command Line Tools, so no Swift tests or device
runtime were verified. The broader threat model in P04.04 and native/device
gates remain open.

## Existing host APIs that are not device APIs

The Control Plane already exposes Workbench operations through
`GET/POST /api/sessions`, `GET/PATCH/POST/DELETE /api/sessions/:id` and
`/api/sessions/:id/recovery-jobs/:jobId/:action` (`server.ts:1533-1595,
988-1021,1688-1746`). Approval listing and decisions are
`GET /api/approvals` and `POST /api/approvals/:id/decision`
(`server.ts:1943-1956`). They use the outer host gate and Workbench services;
they do not bind a request to the companion device/workspace scope. Do not
mount these routes directly as phone operations. A future read-only session or
event API should call the existing Workbench read services and add explicit
device/workspace scope rather than parse session storage or duplicate policy.

The product decision in `docs/DECISIONS.md` keeps phone approval and Undo on
the Mac. The phone protocol must report approval or recovery mutations as
denied/unsupported; a schema sample for a future operation is not authority to
perform it. No mobile approval or recovery-apply route is mounted today.

## Open boundary: direct local-network transport

The current remote gate and the mobile client do not yet compose. A remote
iPhone cannot satisfy `isLocalRequest`. If `NOMO_CONTROL_TOKEN` is configured,
`authorizedRemote` expects that host token, while
`CompanionHTTPClient` sends only the device token as `Authorization`
(`CompanionHTTPClient.swift:260-273`). With no host token, non-loopback requests
are refused. The hosted gateway allowlist does not include `/api/companion/*`
and forwards only its own host token (`apps/control-plane/api/remote-gateway.mjs:80-95`);
it does not inject the host credential while preserving a separate device
credential. This fails closed; it is a release-blocking architecture gap for
direct LAN use, not an authorization bypass. Keep P05.06 open until a reviewed
transport/auth design and a real device round trip prove the path. The gateway
test locks out the envelope and host-invitation routes until that design is
reviewed (`scripts/src/gateway.test.mjs`). Do not weaken the outer host gate or
make invitation/revoke routes device-public to work around it.

P04.01 source inventory is complete. P04.02 now has regression coverage for
known-but-unbound capability negotiation, duplicate capability refusal,
approval/recovery mutation denial and response identity correlation; the shared
validator accepts the corresponding approval refusal without a receipt. This
does not certify the Swift test target or a real transport. The local `swift
test` attempt could not load XCTest because this machine selects Command Line
Tools and has no installed Xcode app; P04.02 remains open for that verification,
security review and device evidence. P04.03-P04.05 remain separate gates.
Relevant local coverage can be rerun with:

```sh
node --test apps/control-plane/api/companion/companion.test.ts apps/control-plane/api/companion/envelope.test.ts
node --test scripts/src/companion-fixtures.test.mjs
node --test scripts/src/gateway.test.mjs
```
