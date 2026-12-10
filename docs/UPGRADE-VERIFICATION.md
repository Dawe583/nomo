# Bounded upgrade verification

This record supersedes missing-feature claims in older plans. It is not F0-F5 completion or provider certification. Source contracts are in [the parity contract](superpowers/specs/2026-09-22-parity-contracts.md).

## Current default-contract addendum (2026-12-07)

The NVIDIA NIM / GLM default in the delivered-scope list below is historical
evidence about frozen source `17a3c94`, not the current default. Current
source and `docs/GUI-UPGRADE-PLAN.md` agree that an unconfigured workspace
keeps `providerId` and `defaultModel` null; the workspace chooses from the
verified catalog, and starting a conversation without a model refuses instead
of silently falling back. Source evidence:
`packages/cli/src/tui/workspace-parity.test.ts:3007-3020`.

## Current local capability addendum (2026-12-08)

This section describes the current tree. It is not covered by the frozen-source
note below, and it is not release proof.

- **Local Project Workspace.** `GET/DELETE /api/project-workspace`, `POST
  /api/project-workspace/access`, `GET .../diff`, `POST .../apply` and `DELETE
  .../workspace` exist (`apps/control-plane/api/server.ts`), with the page at
  `/project-workspace` (`apps/control-plane/ui/src/main.tsx`). The local
  capabilities surface reports `projectWorkspace` only for loopback requests;
  `projects` remains the metadata capability. Project access, apply and
  saved-copy delete require the server's `normal` permission mode and return
  `403` outside it; revoke (`DELETE /api/project-workspace`) remains available
  in every mode. Exact fixture evidence: cancelling the apply dialog sent zero
  POSTs and left both source hashes unchanged; one apply sent exactly one
  `POST /api/project-workspace/apply`, matched the reviewed digest, changed only
  `src/main.ts`, and made no commit or push; re-applying the same pending change
  returned `alreadyApplied:true` without a second write; revoke cleared the
  active project/workspace while retaining the saved copy as
  `requiresConfirmation`; delete removed the saved copy and its sandbox
  directory. The browser flow observed real `403` and `200` responses; the `500`
  evidence-failure path was exercised only with a contract-shaped synthetic
  response, not faulted storage. That `500` body is
  `{error:"project_workspace_evidence_failed", sourceWritten, outcome}` with
  `outcome` one of `applied | already-applied | conflict`; the UI branches its
  copy per outcome, offers only Refresh, and does not blind-retry or
  automatically re-apply. Apply writes one
  signed per-root metadata record with the relative path, change digest,
  operation and outcome; it stores no file content, diff or absolute path and
  adds no fleet event. No production or live-provider claim.
- **AgentRunner exact consent.** Preview `POST /api/agent-runs/preview` returns
  an `id` and `consentDigest`; start `POST /api/agent-runs` accepts exactly
  `{consentId, consentDigest}` and the workbench recomputes the snapshot,
  refusing missing, expired or changed consent
  (`apps/control-plane/api/server.ts`; `packages/workbench/src/index.ts`). The UI
  keeps Start disabled until the explicit consent checkbox is accepted
  (`apps/control-plane/ui/src/agent-runner-consent.tsx`). Exact fixture evidence:
  one preview returned 201, exactly one start returned 201, and the inert runner
  (no shell, provider, files, network or tool responses) recorded one invocation
  with `toolCount 0`; the source repository was unchanged. This proves the
  consent gate and one dispatch on the fixture, not live-provider or production
  behavior. Mediated agent runs remain available in `plan` and `read-only`
  modes, with every tool request filtered by the active mode; unmediated host
  runs require `normal` mode.
- **Approvals pending inbox.** `GET /api/approvals?history=true` merges the
  workbench approval record with the broker's pending holds, deduplicated by
  `holdId`, then applies the existing filters and pagination
  (`apps/control-plane/api/server.ts`). The file broker exposes pending records
  only, so resolved and expired proxy holds are not reconstructed. Approval
  detail shows class, workspace and blast radius only when the server supplies
  real values, and a policy rationale only when the record carries one; missing
  values remain explicitly unknown, and no separate precision measure is claimed
  (`apps/control-plane/ui/src/approval-review.tsx`).
- **Held Workbench approvals.** A held Workbench approval expires at equality
  (`now >= expiresAt`), matching the hold loop and proxy broker. The five
  decision strings are `hold:approved`, `hold:denied`, `hold:expired`,
  `hold:cancelled`, and `hold:refused-after-approval`. An operator denial
  followed by a stop before commit stays `hold:denied` because the terminal
  human decision wins; a pending stop is `hold:cancelled`; approved-then-stop is
  `hold:cancelled` and keeps `approvedBy` because the operator did approve.
  `approvedBy` is written only when the terminal human decision is an approval;
  denials keep `approvalReason`/`approvalMs` and omit `approvedBy`; expiry and
  pending cancellation name no approver. An isolated throwaway approval PTY
  smoke (12/12 checks; real controlling terminal, default Node 24, inert local
  fixture) passed boot, consent, hold/deny with zero dispatch, approve with
  exactly one dispatch, no second dispatch, and `q` exit with terminal restored.
  No tracked `r*` driver covers approval, so this is not tracked-battery or
  release evidence, and the live-provider operator flow remains unverified.
- **Stop recheck.** Stop/abort is rechecked inside the locked side-effecting
  callbacks after `await this.ledger(...)` for plan update, subagent result, and
  managed-document write/delete, not only the outer common guard.
- **Hook capability.** Local `/api/capabilities` advertises `hooks` from
  `wb.agents().hooksSupported` (`apps/control-plane/api/server.ts`), which is
  true exactly when `NOMO_HOOK_COMMANDS` produced a non-empty allowlist
  (`packages/workbench/src/index.ts`). Validation and execution refuse commands
  off that allowlist; cloud advertises `hooks: false`
  (`cloud/capability-gate.mjs`). The GUI hook editor reads the same derived flag
  from `/api/agents`.
- **Reasoning control.** The shipped local contract is the exact provider-native
  `provider-default`/`enabled`/`disabled` mode, validated per model
  (`packages/workbench/src/provider-adapters/reasoning-control.ts`); cloud
  advertises `reasoningControl.api: false`. Effort and budget-token controls
  remain outside the contract; live provider generation is separate.
- **Compaction reasoning.** The compaction summary request now sends the same
  session reasoning control as conversational generation
  (`packages/workbench/src/index.ts`); this is source and fixture evidence, not a
  live-provider claim.

Focused local evidence for these entries: approval-recheck 7/7; server +
project-access 65/65 with one pre-existing skip;
agent-messages/delegate/workbench 47/47; TUI workspace-approval 1/1;
permission-authority/safety-boundaries/harness-refinement 46/46; typecheck exit
0. These are source/fixture checks, not a release claim. No fault-injected
real-store failure and no live-provider run are claimed.

## Delivered scope

The entries below describe frozen source `17a3c94`; they are history, not the
current tree. `apps/desktop` was removed in December 2026, so no packaged
desktop smoke test is possible today, and hooks are implemented now, gated by
the operator command allowlist. Where an entry below contradicts current
behavior, [the handbook](HANDBOOK.md) is authoritative (desktop removal in
section 15).

- New unconfigured sessions use NVIDIA NIM, `https://integrate.api.nvidia.com/v1`, `z-ai/glm-5.3-flash`. Missing credentials require setup. Existing provider/model snapshots remain unchanged; no silent fallback.
- Local project IDs, immutable agent snapshots, allowed-tool enforcement and bounded context/turn budgets are implemented. Project roots and prompts grant no authority. Only the default operator policy was available in that frozen delivery; hooks were unsupported there. Hooks are implemented today, gated by the operator command allowlist; see [the handbook](HANDBOOK.md).
- Compaction preserves the initial system message and complete retained tool groups. Its summary is untrusted user context. Metadata persists; ledger evidence is not rewritten. Context count is actual retained messages, not measured token usage.
- Local background work keeps exact prompts, stable run identity and provider/profile/project snapshots. Admission is bounded to twenty queued runs. Restart never automatically dispatches saved work. Cloud advertises no background queue.
- Local API, cloud and TUI expose signed recovery jobs for explicit operation lists or one exact run. The GUI review selects explicit operation lists; it does not add an exact-run selector. Approval binds an immutable stored digest and boundary. HTTP/TUI apply rechecks explicit digest approval for a repaired paused job; CLI/runtime jobs retain their original signed approval. MCP job apply does not resume paused jobs. Unknown inverse outcomes never grant replay authority.
- Unknown survives cancellation and evidence failures. Mutation admission requires known settled state. A recovery blocker belongs to its exact job and workspace; unrelated recovery cannot clear prior forward uncertainty. Public `lastRecoveryJob:{jobId}` retains diagnostic identity after reload. Its GUI control reads status only and grants no recovery authority.
- GUI retains edited queued drafts through reload, rejection and provider failure. It clears them only after successful explicit submission. Local and cloud agent catalogs remain distinct.

## Verification evidence

Unless a row says otherwise, the rows below describe frozen source `17a3c94`,
not the current tree; the 2026-12-08 addendum above is the current local
evidence. All provider generation tests below use deterministic fixtures, not
production credentials.

| Check | Evidence and boundary |
| --- | --- |
| Workspace check | Fresh `pnpm run check` passed on frozen source `17a3c94`: full typecheck and 1,168 passing tests across eleven workspace suites. The cloud unit run passed 49 tests with four opt-in SQL skips; those four SQL suites were separately executed and passed without skips. |
| SQL | Four isolated SQL suites plus managed cloud and PostgreSQL crash tests. Backend termination, client SIGKILL, restart, signed receipts, drift/ABA refusal and two-client races passed. Physical network partition was not tested. |
| End-to-end | `e2e.mjs`, `e2e-connectors.mjs`, `e2e-final.mjs all`, `e2e-arc.mjs all` passed. Connector fixtures do not certify external accounts. |
| Web build | `pnpm run build` produced a verified cloud artifact from frozen source `17a3c94`. |
| TUI | Real PTY checks covered 40/80/120/200 columns, signals/fatal exit, terminal restoration, paste confirmation refusal and selected-only cancellation. |
| Browser | Actual local API runs, untouched custom-profile defaults, retained queued edits, provider 429, compaction persistence and signed multi-operation recovery were exercised. Layout checks covered 320/768/1280/1440 pixels. A response-injected unknown-state UI check is not runtime unknown certification. Final source `17a3c94` was reloaded and rechecked. Retained-job status survived reload: three GET requests, zero mutations and no approve/resume controls. A new three-step recovery restored all selected documents and returned the session to idle. |
| Desktop | **Historical.** This row describes frozen source `17a3c94`, when `apps/desktop` still existed. Packaged macOS application passed `--smoke-test` and `--smoke-mobile`: bundled runtime, rendered WebView, Blob download and mobile toolbar checks. Fresh temporary data and ephemeral keys were used with provider credentials removed. Both smoke paths passed again after repackaging frozen source `17a3c94`. `apps/desktop` was removed in December 2026, so there is no desktop application to build or smoke-test today; see [the handbook](HANDBOOK.md) section 15. |

Final review found and reproduced legacy single-Undo lifecycle, branch ownership and stop-state gaps. The fixes on `17a3c94` passed the unchanged independent boundary cases plus retained-job diagnostics (5/5), all Workbench/TUI tests (235/235, zero skips), and eight real PTY groups. The final whole-workspace check and the exact-source browser acceptance also passed. These checks establish the bounded local delivery, not the external gates below.

## Prime Agent MCP

The current local host authorizes five tools: `nomo_execute`, `nomo_recovery_plan`, `nomo_recovery_apply`, `nomo_reconcile`, `nomo_recovery_reconcile`. The server implements three additional job tools; they are not authorized in this dogfood setup.

Filesystem authority is only `$HOME/.local/share/void-prime-dogfood/project`. Config, policy, launcher, encrypted captures and journal remain outside that writable directory. A native launcher obtains the existing key from macOS Keychain (`dev.void.prime-recovery`, account `prime-dogfood`) and passes it only through the child environment. Missing or unavailable keys refuse startup; never generate a replacement for retained state. No plaintext key file or key argument is needed.

Actual MCP checks covered write, exact bytes, preview, restore, repeat apply, MCP subprocess restart, parent-session reload with a fresh Python kernel and no recovery-key environment variable, forward/recovery reconciliation, traversal refusal and duplicate-forward no-redispatch after restore. A newer human edit survived drift refusal. Local evidence is retained in `tmp/prime-mcp-evidence.json`, not committed as portable certification.

This explicit managed path does not intercept arbitrary shell/editor tools and does not make noncooperative external writers safe. A plan digest is not policy authorization. Hold and deny refuse execution; interactive approval is not implemented in this MCP transport.

## Still outside this delivery

No entire F0-F5 phase is complete. Remaining work includes dependency closure and time selectors, leases/fencing, general cross-system plans, full server-enforced per-hunk review, streaming capture, pin/retention/GC lifecycle, quota migration, key rotation drills and independent publication/certification.

External provider sandboxes, physical network faults, Windows/Linux native recovery and packaging, physical mobile devices, screen readers, Developer ID/notarization, npm publication and production-like KMS require separate evidence. Browser emulation and ad-hoc signed macOS packaging do not close those gates.

Run the documented local checks against the exact final commit. Local checks do not certify deployment or behavior on a clean machine.
