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
decisions have a stable home. If David prefers the decision log, this file can
move into `docs/DECISIONS.md` unchanged.

Conventions used below:

- **Today** describes code that exists on `main`, with file references.
- **Proposal** marks a design that does not exist yet. Proposed types, routes,
  fields and tables are not APIs; they are shapes for review.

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

The roadmap audit (`docs/roadmap-audit.md` on `atlas/roadmap-audit`, PR #156)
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

