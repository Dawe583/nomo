# ADR 0001: Fleet identity and revocation (Milestone B)

- **Status:** Proposed (needs David's review; nothing here is implemented)
- **Date:** 2026-12-30
- **Author:** Atlas (architecture)
- **Deciders:** David Sak
- **Scope:** NOMO Milestone B, "Hosted control plane and live fleet state"
- **Base:** `main` at `7354a2ef`

There is no ADR directory in the repository today. Decisions are recorded as
dated sections in `docs/DECISIONS.md`, and the memory vault has a decision
template (`docs/memory/vault/governance/Templates/decision-record.md`). This
ADR starts `docs/adr/` with four-digit numbering so later architecture
decisions have a stable home. This location is retained (provisional, pending
David). If David prefers the decision log, this file can
move into `docs/DECISIONS.md` unchanged.

Conventions used below:

- **Today** describes code that exists on `main`, with file references.
- **Proposal** marks a design that does not exist yet. Proposed types, routes,
  fields and tables are not APIs; they are shapes for review.

## Provisional decisions

The ADR status remains **Proposed**. Every default below is an interim working
basis only, and each is **provisional, pending David**. None of them accepts
this ADR or authorizes spending.

| Question | Interim default | Status |
| --- | --- | --- |
| 1. ADR location | Keep `docs/adr/` with four-digit numbering. | provisional, pending David |
| 2. Hosted store | No hosted Neon or Postgres. Milestone B is local-only: one durable single-host store in the Workbench data directory behind a storage interface. No spending is allowed. Hosted storage (B11) is deferred. | provisional, pending David |
| 3. Latency targets | Use the values in section 6.3: p95 <= 1 s same host, p95 <= 5 s cross host, 10 s freshness bound. They still need to be measured; cross-host verification is deferred with cross-host storage. | provisional, pending David |
| 4. Credential format | Keep opaque 60-second grants, stored by digest, with a generation binding (section 4, item 2). | provisional, pending David |
| 5. Reinstate | Revocation is permanent. A revoked agent cannot receive new grants; an operator who needs to continue registers a new agent id (section 5.3). | provisional, pending David |
| 6. Fleet level | A fleet revoke covers every agent in one workspace, matching the per-workspace generation. | provisional, pending David |
| 7. Node retirement | Only the operator may retire a node, explicitly, with a signed `node_retired` ledger entry. Disconnection never retires a node. | provisional, pending David |
| 8. Ledger signing keys | Keep the existing ledger signing configuration and pinned verification key. Node keys are separate and sign acknowledgements only. Leave ledger key rotation to the open item in `docs/OPERATIONS.md`. | provisional, pending David |

The open items in `docs/nomo/CONTRACT.md` (section 10) take these interim
defaults, for this design only; that contract file is not changed by this ADR:

| Contract item | Interim default | Status |
| --- | --- | --- |
| David 1: layering or new match keys | Layering: grant, then agent policy, then class policy (`deny > hold > allow`). The VOID policy grammar stays unchanged. | provisional, pending David |
| David 2: agent id in the grant | The trusted Workbench binds the declared NOMO agent id into the grant. Caller-supplied agent ids never authorize. | provisional, pending David |
| David 3: `observe` and grant denials | `observe` / `observe-only` never forwards a grant denial. | provisional, pending David |
| David 4: optional `agent` field in the ledger | Add the optional `agent: { id, runId? }` body field additively; old entries keep verifying. This is separate from the proposed `fleet` body field in section 7. | provisional, pending David |
| David 5: package name | Keep the current package names (the agent policy package is now `@nomo/agent-policy`) and existing `@void/*` compatibility until a tested, explicit migration. | provisional, pending David |
| David 6: stopping all runs of one agent | Support agent-wide stop through the existing `revokeAgent`, distinct from a run stop and a fleet revoke. | provisional, pending David |
| Max 1: `policy.decided` event | Defer a new `policy.decided` event. Keep the existing `tool_decision` kind and the ledger as the record; any later feed event stays metadata-only, without target, reason text or argument digests. | provisional, pending David |

## 1. Context

### 1.1 What Milestone B asks for

From `docs/superpowers/plans/2026-10-08-nomo-agent-identity-fleet-mvp-and-roadmap.md`,
Milestone B ("Hosted control plane and live fleet state"), purpose: "Manage
several agents and runs without confusing local stop with fleet revocation."

- Store control-plane identity, policy versions, run state, event cursors and
  acknowledgement state in a migration-managed durable store. Neon Postgres and
  Drizzle are named as candidates, "choose only after schema, RLS/isolation,
  backup and operational requirements are reviewed."
- Keep the signed append-only ledger independently verifiable. Define how ledger
  entries reference control-plane rows without making the database the trust
  root.
- Add agent registration, enrollment, credential rotation, status, ownership,
  workspace membership and lifecycle events.
- Add a live feed with explicit `active`, `revoking`, `revoked`,
  `disconnected` and `unknown` states. A fleet revoke is successful only
  after every active enforcement node acknowledges the same generation.
  Disconnected nodes remain unresolved and cannot be reported as safe.
- Add run, agent and fleet-level stop/revoke separately. Record which dispatched
  calls may still complete. Never promise distributed cancellation or undo.
- Add policy rollout preview and rollback of policy versions. (Out of scope for
  this ADR except where it touches identity; see section 13.)

Exit gate: multi-agent tests prove tenant and workspace isolation, stale
credential rejection, complete acknowledgement accounting, disconnected-node
visibility and correct unresolved-call reporting. The event stream can recover
from reconnect without losing or duplicating security-critical transitions.

`docs/CONTEXT.md` ("Trust and enforcement model") states the bar for claiming
fleet-wide revoke:

> Fleet-wide revoke does not exist until the identity registry durably records
> the revocation, active enforcement nodes are inventoried, every required node
> acknowledges before success is returned, disconnected or unacknowledged nodes
> fail closed and carry an explicit reconcile state, and reconciliation can
> prove or repair the revocation. A local revoke must never be presented as
> fleet success.

The roadmap audit in PR #156 (branch `atlas/roadmap-audit`)
records Milestone B as **not shipped**, and notes that `/api/fleet/events`
reports `"scope": "this process only"`.

### 1.2 What exists today

**Local agent grant (Workbench).** `packages/workbench/src/agent-identity.ts`,
`LocalAgentIdentityIssuer`:

- `issue(binding)` returns an opaque 32-byte base64url token (43 characters,
  `TOKEN_PATTERN = /^[A-Za-z0-9_-]{43}$/`). Only its sha256 digest is stored.
  The binding is `principalId`, `workspaceId`, `agentId`, `runId`,
  `upstreamId`, `toolScope`. Issuer `nomo-workbench-local`, audience
  `nomo-inbound-proxy`, TTL `LOCAL_AGENT_GRANT_TTL_MS = 60_000`. One live
  grant per run: issuing again for a run drops the previous grant.
- Expiry is checked on both a monotonic clock and a wall clock. If either clock
  goes backwards, or a clock read fails, `#readNow()` returns null and
  validation fails closed.
- `validate(token, { audience, upstreamId, toolName })` returns the identity or
  null. Wrong audience, wrong upstream, a tool outside scope, expiry,
  revocation and a backwards clock all return null.
- `revoke(runId)` drops one run's grant.
- `revokeAgent(agentId)` drops every grant of the agent and adds the agent to
  an in-memory `#revokedAgents` set, so `issue` refuses it afterwards.
  `isAgentRevoked` and `revokedAgents` read that set. There is no
  reinstate operation.

**Durable local agent revocation (Workbench).** `packages/workbench/src/index.ts`:

- `revokeAgent(agentId, by)` drops the agent's grants, cancels its running
  sessions, calls `persist()`, and writes a signed evidence record per
  affected session through `commitWorkspace(..., "agent_revoke", ...)` with
  body field `revokedAgentId`.
- On restart, `revokedAgents` from the saved snapshot is restored, and
  revocations are also restored from signed evidence: any entry whose body has
  `tool === "agent_revoke"` and a string `revokedAgentId` re-applies
  `revokeAgent`. Work-state node `f3a-local-revocation-persistence` records
  that revocation survives restart even when the agent has no session chain.
- The code comments say it plainly: "Fleet-wide revocation across nodes is not
  claimed." An agent with no sessions leaves no chain record.

**Local MCP OAuth authorization server (Milestone A slice).**
`packages/proxy/src/transport/local-oauth-authorization-server.ts`,
`startLocalOAuthAuthorizationServer`, documented in
`docs/MCP-OAUTH-LOCAL-SERVER.md`:

- Authorization code + PKCE (S256), RFC 8414 metadata, RFC 7009
  `POST /revoke`. Access tokens are opaque, default TTL 60 seconds, max 1 hour,
  bound to an approved `agentId`, upstream and tool scope.
- Codes and tokens live in process memory (`Map`). Revocation removes the token
  in this process only, is not propagated to another process, and disappears on
  `close()`.
- Not wired into the Workbench entrypoint. No refresh tokens, introspection,
  dynamic registration or persistence.

**Fleet feed.** `apps/control-plane/api/fleet-events.ts`, `FleetEventStore`:

- In-memory array capped at `MAX_EVENTS = 500`, per-process sequence number,
  per-session stop acknowledgement map (`pending`, `acknowledged`,
  `unknown`).
- Kinds: `agent_started`, `run_started`, `tool_decision`, `approval`,
  `dispatch_result`, `stop_requested`, `stop_acknowledged`.
- Metadata only by construction: no field can carry a token or prompt text.

`GET /api/fleet/events` in `apps/control-plane/api/server.ts` accepts
`after` and `sessionId` and returns:

```json
{
  "items": [],
  "after": 0,
  "stopAck": "unknown",
  "asOf": "2026-12-30T00:00:00.000Z",
  "scope": "this process only"
}
```

`POST /api/runs/:id/stop` likewise returns
`{ ok: true, ack, scope: "this process only" }`. The control plane binds to
loopback; remote access is opt-in through `authorizedRemote` with
`NOMO_CONTROL_TOKEN` (`apps/control-plane/api/auth.ts`).

**Per-agent policy.** `packages/agent-policy` implements `checkPolicy` with
the grant gate (`nomo:no-grant`, `nomo:outside-grant`), `agents.yaml` and
the VOID class policy. `docs/nomo/CONTRACT.md` status: not wired into the
proxy. Contract section 7: "Stopping every run of one agent at once, across
runs, is not covered by a per-run revoke" was open; the later `revokeAgent`
covers it on one node only.

**Durable storage that exists.** `cloud/` (the paid side) has Postgres tables
`void_cloud_state`, `void_cloud_ledger` and `void_cloud_events`
(`cloud/schema.sql`), with triggers that refuse UPDATE, DELETE and TRUNCATE on
the ledger and events tables (`cloud/0003-append-only-truncate.sql`). The root
`package.json` depends on `@neondatabase/serverless`. There is no fleet,
node or revocation table.

### 1.3 The gap

| Requirement (Milestone B / CONTEXT) | Today |
| --- | --- |
| Durable identity registry | None. Grants and revoked-agent sets are in memory; local revocation persists only in one Workbench data directory and its evidence chains. |
| Node inventory | None. No enforcement node has an identity. |
| Revocation across processes | None. OAuth `/revoke`, `revoke(runId)` and `revokeAgent` act inside one process. |
| Revocation across hosts | None. |
| Acknowledgement barrier | Only per-session stop acknowledgement inside one process. |
| Disconnected / unacknowledged nodes visible and unresolved | None. The feed cannot see another process; its own comment says "a killed child's final state is not observable here". |
| Reconnect without losing or duplicating security transitions | The feed keeps the last 500 events in memory; a cursor older than the retained window silently returns a partial list. |
| Ledger stays the trust root | Locally yes (revocation restored from signed `agent_revoke` evidence). No cross-node evidence link exists. |

## 2. Decision drivers

1. **Truthful revocation.** Fleet revoke may be reported successful only when
   the registry durably holds it and every required node acknowledged the same
   generation. Disconnected nodes stay unresolved (`docs/CONTEXT.md`).
2. **Fail closed.** Unknown identity, scope, policy, broker, revocation or
   ledger state denies. `observe-only` is never an error fallback.
3. **Ledger boundary.** The ledger exposes append and read, never update; it is
   hash-chained and signed per entry. The database must not become the trust
   root, and no second ledger may be added (README contributing rule).
4. **Secrets.** Token, prompt and secret values never enter logs, events, ledger
   payloads or durable workspace state.
5. **Identity is bound by the trusted host.** Caller-supplied `agentId` and
   `runId` are metadata, not authority. Operator, agent principal and run are
   distinct identities.
6. **Local-first operation.** A single local Workbench must keep working without
   a hosted database, and existing `@void/*` state and ledgers stay readable.
7. **Few dependencies.** A feature that adds a dependency will be declined
   unless justified; prefer `node:crypto` and storage already in the repo.
8. **Deterministic policy.** `checkPolicy` does no network calls and reads no
   clock; expiry and revocation reach it as a null identity
   (`docs/nomo/CONTRACT.md` section 3).
9. **Compatibility.** Existing local behavior, response shapes and the
   `"this process only"` honesty must not regress.

## 3. Options considered

### Option 1: Shared database-backed revocation list

A central durable store (Postgres, as the plan suggests) holds agents, nodes and
revocations. Every enforcement node reads the revocation state from the store on
each call, or on a short cache interval.

- Pros: simple mental model; one place to query; durable by construction;
  natural home for node inventory and acknowledgement rows; reuses the Postgres
  already used by `cloud/`.
- Cons: every call depends on the store being reachable, or on a cache whose
  staleness becomes the revocation latency. A node that cannot reach the store
  must either fail closed (availability loss) or trust its cache (stale
  allow). A database row is not signed evidence, so on its own it cannot prove
  a revocation to a third party, and a compromised database credential could
  delete or alter rows unless the table is append-only and mirrored to the
  ledger. Cross-host push is not provided; nodes poll.

### Option 2: Signed short-lived agent credentials plus a revocation event stream

The issuer signs short-lived credentials (for example Ed25519, which
`packages/ledger` already supports as `Alg = "ed25519"`). Nodes verify the
signature locally and subscribe to a stream of signed revocation events keyed by
a monotonically increasing generation. A node that has not heard from the stream
within a freshness bound treats its revocation view as stale.

- Pros: verification needs no round trip per call; propagation is push-based, so
  latency is bounded by delivery rather than a poll interval; signed events can
  be verified offline and linked to ledger entries; the short lifetime bounds
  exposure even if an event is missed; fits the existing 60-second grant TTL.
- Cons: introduces signing keys for credentials and a key distribution and
  rotation problem; changing the grant from opaque to signed is a format change
  for the inbound proxy; a stream needs durable cursors and replay; freshness
  bounds depend on clocks and heartbeats.

### Option 3: SPIFFE-like workload identity

Each enforcement node and agent workload receives a SPIFFE-style identity
(SVID) from a workload identity authority, with attestation of the workload and
short-lived X.509 or JWT credentials rotated automatically.

- Pros: strong, standard workload identity; automatic rotation; mutual TLS
  between nodes; good fit for large multi-host fleets.
- Cons: requires running and operating an identity authority (for example
  SPIRE) or building an equivalent; attestation assumes infrastructure NOMO does
  not control on a developer laptop; large new dependency and operational
  surface; does not by itself define revocation generations, acknowledgement
  accounting or disconnected-node reporting, which are the Milestone B exit
  criteria. Disproportionate for the local-first product today.

### Option 4 (status quo plus persistence): persist the local revoked-agent set per node

Write each node's revoked agents to its own durable file and reload on start.

- Pros: already partly done (`f3a-local-revocation-persistence`).
- Cons: still one node. No inventory, no propagation, no acknowledgement. Does
  not meet Milestone B.

### Comparison

| Criterion | 1. DB list | 2. Signed credentials + stream | 3. SPIFFE-like | 4. Local persistence |
| --- | --- | --- | --- | --- |
| Durable revocation record | Yes | Yes, if the stream is persisted | Depends on deployment | Per node only |
| Propagation latency | Poll interval or per-call read | Push, bounded by delivery | Short credential TTL, revocation lists vary | None |
| Works offline, local-first | Only with a local store | Yes, with a local stream log | No | Yes |
| Acknowledgement accounting | Possible with rows | Possible with rows or signed acks | Not provided | No |
| Signed, third-party verifiable evidence | No, unless mirrored to ledger | Yes | Yes for identity, not for revocation | Local ledger only |
| New dependencies / operations | Postgres for hosted mode | None required (`node:crypto`) | Identity authority | None |
| Fits existing opaque grants | Yes | Needs an additive binding, not necessarily signed grants | Replaces grant model | Yes |

## 4. Decision

**Proposed: a hybrid of Option 1 and Option 2, with the ledger as the evidence
root.**

1. **Durable revocation registry with generations.** A fleet registry stores
   agents, enforcement nodes, and an append-only log of revocation records.
   Each revocation record carries a monotonically increasing **generation** per
   workspace (provisional, pending David). The registry is the durable record
   CONTEXT requires. Milestone B is **local-only**, with storage behind a small
   interface (provisional, pending David):
   - **Local:** a single-host store in the Workbench data directory, shared by
     the local enforcement processes on that host. This is the only
     implementation in Milestone B.
   - **Hosted (deferred, not part of Milestone B):** Postgres, reusing the
     `cloud/` migration style and the append-only trigger pattern from
     `cloud/0003-append-only-truncate.sql`. No hosted Neon or Postgres is
     provisioned or used, because no spending is allowed. A later decision by
     David would be required before adding another implementation behind the
     same interface.
2. **Short-lived credentials stay as they are, plus a generation binding.**
   Grants remain opaque 32-byte tokens with a 60-second TTL, stored by digest,
   exactly as `LocalAgentIdentityIssuer` and the local OAuth server issue them
   today. Proposal: the issuer records the registry generation at which a grant
   was issued, and validation refuses a grant whose agent was revoked at a
   later generation. No signed agent credential format is introduced in
   Milestone B (provisional, pending David). Signed credentials remain a possible later step if nodes must
   validate grants without reaching their issuer.
3. **Signed revocation event stream.** Each registry change is published as a
   signed event (generation, kind, subject, ledger reference). Enforcement nodes
   subscribe, apply events in generation order, persist the last applied
   generation, and acknowledge it. Events are signed with the node's or
   registry's existing ledger-style Ed25519 key material so a node can verify an
   event without trusting the transport or the database.
4. **Acknowledgement barrier.** A fleet revoke enters `revoking` and becomes
   `revoked` only when every node in the inventory snapshot taken at that
   generation has acknowledged that generation or a later one. Nodes that are
   disconnected or silent stay unresolved and are listed as such.
5. **Freshness fail-closed.** A node that has not confirmed its revocation view
   is current within a freshness bound refuses new calls for agents in that
   workspace (`nomo:no-grant` at the grant gate) until it resynchronizes. This
   is what makes a disconnected node safe rather than merely "unknown".

Why not the others:

- Option 1 alone makes revocation latency equal to a poll interval or adds a
  store round trip to every call, and database rows are not signed evidence.
- Option 2 alone has no durable node inventory or acknowledgement accounting,
  and signed credentials add key management before it is needed.
- Option 3 adds an identity authority and operational burden out of proportion
  to a local-first product, and still leaves acknowledgement accounting to be
  designed.
- Option 4 is already the local behavior and does not cross a process boundary.

### 4.1 Ownership of state

| State | Single owner | Readers |
| --- | --- | --- |
| Agent registration, node inventory, revocation generations | Fleet registry | Enforcement nodes, control-plane API, feed |
| Live grants (opaque token digests) | The issuer that minted them (Workbench issuer or local OAuth server) | Inbound proxy validation |
| Applied generation and freshness | Each enforcement node | Registry (as acknowledgements) |
| Evidence of issue, rotate, revoke, acknowledge | Signed ledger of the workspace | Verifiers, UI, reconciliation |
| Feed projection | Control-plane API, derived from registry and ledger references | UI |

## 5. Agent identity model and credential lifecycle

### 5.1 Identities

Following `docs/CONTEXT.md`, these stay distinct:

- **Operator principal:** the human or account that registers agents and
  requests revocation. Locally this is the server-derived `local-operator`
  label; a caller-supplied name is never a verified principal.
- **Agent principal:** the registered agent, `agentId` matching
  `^[a-z0-9][a-z0-9._-]{0,63}$` as in `docs/nomo/CONTRACT.md`.
- **Enforcement node (proposal):** a process that validates grants and enforces
  policy, for example a Workbench process with its inbound proxy, or a hosted
  proxy instance. Each node gets a `nodeId` and a public key at enrollment.
- **Workspace:** the isolation boundary rules already match on.
- **Run:** one execution of an agent, holding at most one live grant.

### 5.2 Proposed registry records

Proposal, not an existing schema:

```ts
type FleetAgentRecord = {
  readonly tenantId: string;
  readonly workspaceId: string;
  readonly agentId: string;
  readonly owner: string;            // operator principal that answers for it
  readonly status: "active" | "revoked";
  readonly registeredAt: string;
};

type FleetNodeRecord = {
  readonly tenantId: string;
  readonly nodeId: string;
  readonly publicKey: string;        // SPKI, used to verify acknowledgements
  readonly workspaces: readonly string[];
  readonly enrolledAt: string;
  readonly retiredAt?: string;       // explicit retirement removes it from future inventories
  readonly lastSeenGeneration: number;
  readonly lastHeartbeatAt: string;
};

type FleetRevocationRecord = {
  readonly tenantId: string;
  readonly workspaceId: string;
  readonly generation: number;       // strictly increasing per workspace
  readonly level: "run" | "agent" | "fleet";
  readonly agentId?: string;
  readonly runId?: string;
  readonly requestedBy: string;      // verified operator principal
  readonly reason?: string;          // bounded operator text, never a secret
  readonly ledger: { readonly workspace: string; readonly seq: number; readonly hash: string };
  readonly inventory: readonly string[]; // nodeIds required to acknowledge
};
```

### 5.3 Lifecycle

- **Register.** An operator registers an agent in a workspace. Registration is
  recorded in the registry and appended to the ledger. An unregistered agent
  cannot receive a fleet grant; `checkPolicy` already denies undeclared agents
  with `nomo:unknown-agent`.
- **Enroll node.** A node enrolls with a public key and the workspaces it
  enforces. Enrollment requires operator authorization. A node that is not
  enrolled cannot acknowledge.
- **Retire node (provisional, pending David).** Only the operator may retire a
  node, explicitly, and the retirement is appended to the ledger as
  `node_retired`. Disconnection never retires a node. A retired node is
  excluded from later inventories and cannot acknowledge. If a retired node is
  listed as unresolved for an earlier revocation, the operator's recorded
  retirement resolves that node's entry as retired, distinct from an
  acknowledgement; it is never displayed as if the node acknowledged.
- **Issue.** The issuer (Workbench `LocalAgentIdentityIssuer.issue` or the
  OAuth token endpoint) mints an opaque grant only if the agent is registered,
  not revoked at the node's applied generation, and the node is fresh. The
  grant keeps its audience `nomo-inbound-proxy`, upstream and tool-scope
  binding.
- **Rotate.** Proposal: rotation issues a new grant for the same run and drops
  the previous one, which `issue` already does for a run ("one live grant per
  run"). Node keys rotate by enrolling a new key that the old key signs, and
  retiring the old key; the retired key's later acknowledgements are refused.
  Ledger signing-key rotation is a separate open item
  (`packages/ledger/src/rotation-drill.test.ts` notes the trust set and
  rotation record are open in `docs/OPERATIONS.md`); this ADR does not change
  it. Milestone B keeps the existing ledger signing configuration and pinned
  verification key; node keys are separate and sign acknowledgements only
  (provisional, pending David).
- **Revoke.** Three levels, kept separate as Milestone B requires:
  - *run*: today's `revoke(runId)`, plus a registry record when the run is
    fleet-visible.
  - *agent*: today's `revokeAgent(agentId)` on each node, driven by a registry
    generation.
  - *fleet*: every agent in one workspace, one generation (provisional,
    pending David).
  Revocation is permanent in this design (provisional, pending David). There is
  no reinstate today, and none is added; an operator who needs to continue
  registers a new agent id.
- **Expire.** Grants expire after 60 seconds on both clocks. Expiry is a bound
  on exposure, not a substitute for revocation.

## 6. Revocation propagation and latency target

### 6.1 Flow (proposal)

```
operator revoke ──▶ registry appends revocation at generation G (durable)
                ──▶ ledger append of the revocation evidence (signed)
                ──▶ stream publishes signed event {G, level, subject, ledger ref}
node receives  ──▶ verify signature, check G is next or later, apply:
                   revokeAgent / revoke(runId) locally, persist applied G
               ──▶ send signed acknowledgement {nodeId, G, appliedAt}
registry       ──▶ when every node in inventory(G) acknowledged >= G:
                   state revoking ──▶ revoked
               ──▶ ledger append of the completion (or of unresolved nodes)
```

The ledger append of the revocation happens before the event is published, so a
published event always has evidence behind it. If the ledger append fails, the
revocation is not published as accepted and the operator sees an error; the
registry transaction is rolled back or marked failed. This mirrors the existing
rule that a failed evidence append prevents dispatch.

### 6.2 Delivery

- Nodes keep a durable cursor (last applied generation). On reconnect a node
  asks for events after its cursor and applies them in order. Replaying an
  event already applied is a no-op, so reconnect neither loses nor duplicates a
  security transition.
- If the requested cursor is older than retained history, the node receives a
  snapshot of current revocations at a generation, verifies it, and applies it
  as a whole. It never treats a gap as "nothing revoked".
- Transport proposal: nodes pull or hold a stream from the control plane over
  the existing authenticated channel. Milestone B uses this local channel only.
  A future hosted implementation could use Postgres `LISTEN/NOTIFY` as a
  wake-up, never as the record; that is deferred.

### 6.3 Latency targets (provisional, pending David; to be measured)

| Path | Target |
| --- | --- |
| Revocation committed to applied on a connected node, same host | p95 <= 1 s |
| Revocation committed to applied on a connected node, cross host | p95 <= 5 s |
| Freshness bound: node without a confirmed view refuses new calls | 10 s after last confirmed contact |
| Upper bound on a disconnected node's exposure | freshness bound, because the node fails closed; the 60 s grant TTL is a second, independent bound |

These numbers are accepted as interim targets (provisional, pending David).
They are not measurements. Milestone B measures the same-host target; the
cross-host target is retained for a possible later cross-host implementation.

## 7. Ledger records and ledger boundaries

- The ledger stays append-only, hash-chained and signed per entry
  (`JsonlEntry`: `workspace`, `seq`, `body`, `prev_hash`, `hash`,
  `key_id`, `alg`, `signature`). Fleet code only appends and reads.
- New evidence uses **additive body fields**, the same technique
  `packages/ledger/src/attribution.ts` documents: old entries keep verifying
  because their bytes do not change.
- Existing local evidence is kept: `tool: "agent_revoke"` with
  `revokedAgentId` continues to restore local revocations on restart.
- Proposed additive body fields for fleet events:
  - `fleet: { generation, level, nodeId?, event }` where `event` is one of
    `agent_registered`, `node_enrolled`, `node_retired`,
    `credential_rotated`, `revocation_requested`, `revocation_applied`,
    `revocation_acknowledged`, `revocation_completed`,
    `node_disconnected`, `node_reconciled`.
  - `ledger` references from registry rows point to `workspace`, `seq`
    and `hash`. The registry references the ledger; the ledger never depends
    on the registry to verify.
- Never written to the ledger: token values, token digests that could be used
  to correlate a bearer, prompts, tool arguments (only existing digests),
  secrets.
- Milestone B keeps the existing ledger signing configuration and pinned
  verification key. Node keys sign acknowledgements only. The optional
  `agent: { id, runId? }` body field from `docs/nomo/CONTRACT.md` section 9 is
  added additively (provisional, pending David).
- The database is not a trust root. A verifier with the ledger and the
  verification key can check that a revocation was recorded, without the
  database. Registry rows that disagree with ledger evidence are a
  reconciliation fault, reported as such.
- No second ledger. The registry log is an operational index of ledger-backed
  events, not an independent evidence chain.
- Anchoring (`packages/ledger/src/anchor.ts`) stays as it is: an anchor
  detects truncation by whoever holds it, and fleet records inherit that limit.

## 8. Interaction with R0–R3 policy

- Revocation acts at **gate 0 (grant)**, before agent policy and class policy
  (`docs/nomo/CONTRACT.md` section 1). A revoked, stale or unverifiable
  identity reaches `checkPolicy` as `identity: null` and is denied with
  `nomo:no-grant`. `checkPolicy` stays deterministic and does no I/O; the
  node resolves freshness and revocation before calling it.
- Revocation never changes a call's reversibility class. R0 (fully reversible),
  R1, R2 and R3 (irreversible) keep their meanings, and an unclassified call is
  still treated as `r3`.
- `observe` / `observe-only` posture never forwards a grant denial,
  including a denial caused by revocation or staleness (contract section 6
  proposal).
- Layering, the declared agent id carried by the grant, and the refusal to
  forward grant denials in `observe` follow the "Provisional decisions"
  section (provisional, pending David).
- Held approvals: before dispatch, scope, expiry, revocation, policy digest and
  current decision are rechecked (`docs/CONTEXT.md`). A hold approved before a
  revocation is refused at dispatch if the agent or run was revoked in between.
- A call already dispatched before the revocation was applied may still
  complete. The completion record lists such calls as unresolved until their
  result is known. Revocation does not cancel dispatched calls and does not
  undo side effects.
- Policy rollout preview and rollback (also Milestone B) are not decided here.
  A policy version change must not reinstate a revoked agent.

## 9. `/api/fleet/events` contract change (proposal)

Today the route returns `items`, `after`, `stopAck`, `asOf` and
`scope: "this process only"`. The proposal is additive: existing fields keep
their meaning, and local mode keeps reporting `"this process only"`.

```json
{
  "items": [],
  "after": 42,
  "stopAck": "unknown",
  "asOf": "2026-12-30T00:00:00.000Z",
  "scope": "fleet",
  "generation": 42,
  "cursor": "g42",
  "snapshotRequired": false,
  "nodes": [
    { "nodeId": "node-a", "state": "revoked", "appliedGeneration": 42 },
    { "nodeId": "node-b", "state": "disconnected", "appliedGeneration": 40 }
  ],
  "revocations": [
    {
      "generation": 42,
      "level": "agent",
      "agentId": "demo-support-bot",
      "state": "revoking",
      "acknowledged": ["node-a"],
      "unresolved": ["node-b"],
      "unresolvedCalls": 1
    }
  ]
}
```

Rules:

- `scope` is `"fleet"` only when the server reads a durable registry with a
  node inventory. Otherwise it stays `"this process only"`, and the new fields
  are absent.
- `after` stays the numeric cursor for compatibility. `cursor` is the
  durable generation cursor. A client that reconnects with a cursor older than
  retained history gets `snapshotRequired: true` and must reload state.
- Node `state` is one of `active`, `revoking`, `revoked`,
  `disconnected`, `unknown`, as Milestone B lists.
- A revocation's `state` is `revoked` only when `unresolved` is empty.
- New event kinds (proposal): `agent_revoked`, `revocation_acknowledged`,
  `node_disconnected`, `node_reconciled`. They stay metadata-only.
- Proposed write routes, all operator-authorized and idempotent by key:
  `POST /api/fleet/agents`, `POST /api/fleet/nodes/enroll`,
  `POST /api/fleet/revoke` with `level`, and
  `POST /api/fleet/nodes/:nodeId/ack` signed by the node key. None exists
  today.
- The UI renders these states and never computes them.

## 10. Failure modes

| Failure | Behavior |
| --- | --- |
| Node offline when a revocation is published | Node is `disconnected`; the revocation stays `revoking`; the node is listed under `unresolved`. On reconnect the node resynchronizes before accepting calls. If it cannot confirm freshness within the bound, it refuses new calls. |
| Node restarts | It reloads its applied generation and local revocations (today from snapshot and signed `agent_revoke` evidence), then resynchronizes from its cursor before accepting calls. |
| Registry unavailable | No new fleet grants are issued. Nodes keep enforcing already applied revocations and fail closed when freshness lapses. Milestone B uses only the local single-host store (provisional, pending David). |
| Ledger append fails | The revocation is not reported as accepted or completed; the operator gets an error. Same principle as "ledger append fails, deny". |
| Clock skew between hosts | Generations, not timestamps, order revocations. Expiry keeps using the local monotonic and wall clocks; a backwards clock already fails closed. Heartbeat freshness uses elapsed monotonic time on the receiving side where possible. |
| Clock skew on acknowledgement times | `appliedAt` is informational. Completion depends on acknowledged generation, not on timestamps. |
| Split brain (two registries accepting writes) | Only one writer holds the generation sequence per workspace, enforced by a lease or a unique constraint on `(tenant, workspace, generation)`. A node that sees two different signed events for the same generation treats the registry as faulted, fails closed for that workspace, and reports `unknown`. |
| Conflicting or forked event signatures | Same as split brain: fail closed and report. |
| Duplicate delivery or replayed acknowledgement | Idempotent by generation and node. An acknowledgement for an older generation does not satisfy a newer one. |
| Acknowledgement from a retired or unknown node key | Rejected. |
| Stream gap | Snapshot resync; never interpreted as no revocations. |
| Feed overflow | The in-memory 500-event cap remains for local mode. Fleet mode reads durable history, so a slow consumer cannot lose a security transition. |

## 11. Security considerations

- **Authority.** Revocation and enrollment requests are authorized as the
  operator. Agent-supplied identifiers never authorize. Node acknowledgements
  are signed by the enrolled node key.
- **Forged revocations.** A forged revocation is a denial of service, not a
  privilege gain, but it is still refused: events are signed and verified, and
  nodes reject events from unknown keys.
- **Suppressed revocations.** A node that stops receiving events fails closed
  after the freshness bound, so suppression degrades availability, not safety.
- **Rollback.** A registry restored from an older backup could lose
  revocations. Nodes persist their highest applied generation and refuse a
  registry view with a lower generation until an operator reconciles. Ledger
  evidence and anchors help detect the rollback.
- **Tenant and workspace isolation.** Every registry row carries tenant and
  workspace. Hosted storage must enforce isolation (the plan names RLS as a
  review item); the exit gate requires multi-agent isolation tests.
- **Secrets.** Tokens stay in memory at the issuer, stored by digest. Events,
  feed items, ledger bodies and acknowledgements carry identifiers and
  generations only.
- **Transport.** Remote control-plane access stays opt-in and bearer-only
  behind a TLS gateway, as `auth.ts` describes. Node streams use the same
  boundary.
- **Acknowledgement honesty.** An acknowledgement means the node applied the
  revocation to future calls. It does not mean in-flight calls finished.
- **Review.** Breach reviews the design and implementation before fleet scope
  is enabled by default.

## 12. Migration and rollout plan

1. **Design review.** David reviews this ADR and answers section 14. No code
   before acceptance.
2. **Local registry, no behavior change.** Add the registry interface and the
   local single-host store. Import existing local revocations from the
   Workbench snapshot `revokedAgents` and from signed `agent_revoke`
   evidence. Local responses keep `scope: "this process only"`.
3. **Node identity and generations on one host.** Enroll the local Workbench
   process as a node. Record generations. Existing `revokeAgent` and
   `revoke(runId)` write registry records and ledger evidence.
4. **Stream and acknowledgements across processes on one host.** Two processes
   on one machine; revocation in one is applied and acknowledged by the other.
5. **API contract.** Add the additive `/api/fleet/events` fields behind a
   capability check; `scope: "fleet"` only when the durable registry and node
   inventory are present.
6. **OAuth integration.** The local OAuth server consults the registry for
   revoked agents and persists revocations through the same registry, so RFC
   7009 revocation survives restart and reaches other processes. Depends on
   Milestone A persistence work.
7. **Default on, local only.** Enable fleet scope by default only after
   Probe's exit-gate tests and Breach's review pass. Completion of Milestone B
   does not depend on hosted or cross-host storage (provisional, pending David).

Deferred beyond Milestone B (provisional, pending David): cross-host hosted
Postgres schema and migrations and tenant isolation in a hosted database. This
requires a new decision by David approving hosted storage and any cost. Until
then, the storage interface keeps the option open without provisioning anything.

Rollback: every step is additive. Disabling fleet mode returns the server to
`scope: "this process only"`. Existing ledgers and local revocation evidence
stay readable throughout. No state is renamed or deleted.

## 13. Implementation breakdown

Issues are proposed here and were not opened on GitHub by this ADR. Milestone B
items are local-only (provisional, pending David). B11 is deferred and is not a
dependency for any other item.

| # | Issue | Owner | Depends on | Acceptance criteria |
| --- | --- | --- | --- | --- |
| B1 | Define fleet registry interface and record types (agents, nodes, revocations, generations) | Fleet | ADR accepted | Types match section 5.2 or a reviewed revision; generation strictly increases per workspace; interface has append and read only for revocations; unit tests cover ordering and duplicate generations. |
| B2 | Local durable registry store in the Workbench data directory, importing existing `revokedAgents` and `agent_revoke` evidence | Fleet | B1 | Restart keeps every previously revoked agent revoked; import is idempotent; an agent revoked with no sessions stays revoked; no token values written. |
| B3 | Node enrollment and node key handling | Fleet | B1 | Enrolled node has `nodeId` and public key; unenrolled node cannot acknowledge; retired node is excluded from later inventories; retired key acknowledgements refused. |
| B4 | Signed revocation events, cursor replay and snapshot resync | Ledger | B1 | Events signed with Ed25519 via existing ledger signing helpers; verification fails on tampered event; replay is idempotent; a cursor older than retained history yields a verified snapshot, never an empty result. |
| B5 | Ledger evidence for fleet identity and revocation events with additive body fields | Ledger | B4 | Existing entries and existing `agent_revoke` restore keep verifying; new bodies carry `fleet` fields; no token, digest-of-token, prompt or argument values; existing ledger verifiers (`packages/verifier`, `scripts/ledger-verify.mjs`) accept mixed old and new chains. |
| B6 | Enforcement node client: apply events, persist applied generation, freshness fail-closed | Fleet | B2, B4 | Revocation applied calls existing `revokeAgent` / `revoke(runId)`; stale node refuses new calls after the freshness bound; restart resynchronizes before accepting calls; lower-generation registry view refused. |
| B7 | Acknowledgement barrier and node states `active`, `revoking`, `revoked`, `disconnected`, `unknown` | Fleet | B3, B6 | Revocation becomes `revoked` only when every inventoried node acknowledged the same or later generation; disconnected nodes remain `unresolved`; unresolved dispatched calls are counted. |
| B8 | Additive `/api/fleet/events` fields and proposed fleet write routes | Harbor | B7 | Existing response fields unchanged; `scope` is `"fleet"` only with durable registry and inventory; reconnect with old cursor returns `snapshotRequired`; write routes operator-authorized and idempotent; same loopback/remote auth gate as other API routes. |
| B9 | Grant gate integration: revoked or stale identity reaches `checkPolicy` as null; held approvals recheck revocation before dispatch | Warden | B6 | Revoked agent denied `nomo:no-grant`; stale node denied; `observe` never forwards these denials; hold approved before revocation refused at dispatch; R0–R3 classification unchanged. |
| B10 | Local OAuth server: consult registry for revoked agents, persist RFC 7009 revocation through the registry | Vector | B2, Milestone A persistence | Token revoked in one process is refused in another process sharing the registry; revocation survives restart; metadata unchanged unless new endpoints are implemented; no upstream token passthrough. |
| B11 (deferred; provisional, pending David) | Hosted Postgres schema and migrations for registry, inventory and acknowledgements, append-only revocation table, tenant isolation | Cloud | B1, David approves hosted storage | Migrations reversible or additive; UPDATE/DELETE/TRUNCATE refused on revocation records; cross-tenant reads fail in tests; no paid resources created without approval. |
| B12 | Milestone B exit-gate test suite: isolation, stale credentials, acknowledgement accounting, disconnected nodes, unresolved calls, reconnect | Probe | B7, B8, B9 | Tests fail before implementation and pass after; reconnect neither loses nor duplicates security transitions; latency targets from section 6.3 measured and reported. |
| B13 | Security review of registry, stream, acknowledgements, rollback and split-brain handling | Breach | B6, B7, B8 | Written findings; forged, replayed and retired-key acknowledgements refused; rollback and split-brain cases fail closed; no secrets in events or ledger. |
| B14 | Operator documentation: local revoke versus fleet revoke, states, limits | Fleet (docs with Scribe if assigned) | B8 | Docs state that revocation does not cancel dispatched calls or undo effects; local mode still says "this process only". |

Out of scope for this ADR: policy rollout preview and rollback, refresh tokens
and introspection, SPIFFE-style workload identity, UI design of the fleet view.

## 14. Open questions for David

These questions remain open until David confirms them. Each now points to an interim default.

1. **ADR location.** Keep `docs/adr/0001-fleet-identity-revocation.md`, or move
   the decision into `docs/DECISIONS.md`?
   - Interim default: Keep `docs/adr/`. **provisional, pending David.**
2. **Hosted store.** Is Postgres (Neon, already a dependency of `cloud/`)
   approved for the hosted registry, and is any hosted database spend allowed?
   Until then, is the local durable store enough for Milestone B?
   - Interim default: No hosted Neon/Postgres; local-only behind a storage interface. **provisional, pending David.**
3. **Latency targets.** Are p95 1 s same host, 5 s cross host, and a 10 s
   freshness bound acceptable?
   - Interim default: Keep the targets as proposed in section 6.3. **provisional, pending David.**
4. **Credential format.** Keep opaque grants with a generation binding (this
   proposal), or move to signed short-lived credentials in Milestone B?
   - Interim default: Keep opaque grants with a generation binding. **provisional, pending David.**
5. **Reinstate.** Should a revoked agent ever be re-admitted, and if so by whom
   and with what evidence? Today revocation is permanent.
   - Interim default: Revocation remains permanent; no reinstate. **provisional, pending David.**
6. **Fleet level.** Does "fleet" revoke mean all agents in a workspace, or all
   agents in a tenant?
   - Interim default: Fleet revoke covers one workspace. **provisional, pending David.**
7. **Node retirement.** Who may retire a node that is permanently gone, so a
   revocation is not stuck `revoking` forever? Retirement must be recorded and
   must not be automatic on disconnect.
   - Interim default: Only the operator retires a node, explicitly and with ledger evidence. **provisional, pending David.**
8. **Ledger signing keys per node.** Does each node sign its own evidence with
   its own key, and how does that interact with the open ledger key-rotation
   trust set in `docs/OPERATIONS.md`?
   - Interim default: Keep existing ledger signing keys; node keys sign acknowledgements only. **provisional, pending David.**
9. **Contract items.** The open `docs/nomo/CONTRACT.md` items (layering, grant
   carrying the declared agent id, `observe` never bypassing grant denial)
   affect B9. Are they confirmed?
   - Interim default: Use the contract defaults listed in Provisional decisions. **provisional, pending David.**

## 15. References

- `docs/superpowers/plans/2026-10-08-nomo-agent-identity-fleet-mvp-and-roadmap.md` (Milestones A and B)
- `docs/CONTEXT.md` (trust and enforcement model, fleet-wide revoke bar, ledger)
- `docs/nomo/CONTRACT.md` (grant, gates, stop path, ledger proposal)
- `docs/MCP-OAUTH-LOCAL-SERVER.md` (Milestone A slice and limitations)
- `docs/NOMO-LOCAL-IDENTITY-DEMO.md` (stop acknowledgement, process scope)
- `packages/workbench/src/agent-identity.ts`, `packages/workbench/src/index.ts`
- `packages/proxy/src/transport/local-oauth-authorization-server.ts`
- `apps/control-plane/api/fleet-events.ts`, `apps/control-plane/api/server.ts`
- `packages/ledger/src/attribution.ts`, `packages/ledger/src/store.ts`, `packages/ledger/src/anchor.ts`
- `cloud/schema.sql`, `cloud/0003-append-only-truncate.sql`
- `.nomo/work-state.json` nodes `f3-identity-fleet-truth`, `f3a-local-revocation-persistence`
