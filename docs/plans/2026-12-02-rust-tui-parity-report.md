# Rust TUI operator-surface parity report (living document)

> Living-snapshot caveat (2026-12-06): the in-flight statements below are
> stale. Nodes r41-r46 are done in `.nomo/work-state.json`; current source is
> authoritative.

Status as of 2026-12-02 evening, HEAD 9c1dc301. This document is the
evidence package for the strangler migration's completion assessment:
every claim cites the gate that verified it. It is updated as the final
waves land; the endgame assessment happens when the queue empties.

## Scale

- Rust crate: ~20.7k lines across packages/tui-rs/src/*.rs
- TS reference surface: workspace.ts 16.8k lines plus satellite modules
- Verification fleet: 20 wave PTY drivers + narrow driver, cargo 268/268,
  transport tests 83/83, parallel battery wall time ~76s

## Wire surfaces landed (server-computed, riding the snapshot)

| surface | wave | driver evidence |
|---|---|---|
| transcript + paging, composer, approvals, providers | r0-r12 base | narrow + wave drivers |
| project offer | r14 | production chain assertions in all drivers |
| usage records | r18 | r18 18/18 |
| ledger chains | r19 | r19 19/19 |
| documents + operations | r20 | r20 driver |
| settings read + write with digest-confirmed preview | r21-r23 | r21/r22b/r23 drivers |
| undo/rewind/recovery/compact/rename/archive/export | r23-r28 | r23a-r28 drivers |
| queue + cancel + inflight join | r22b/r28 | r22b/r28 drivers |
| clipboard copy (OSC52) | r33 | r33 driver |
| runs | r34 | r34 driver |
| health | r35 | r35 driver incl. genuine revoked-agent fail rows |
| tools catalog | r36 | r36 driver |
| memory/context/policy+permissions/projects, session.create project+agent | r37 | r37 23/23 |
| /retry mutation, two-key discipline | r38 | r38 19/19 |

## Waves in flight or queued (updated 2026-12-02 21:40)

- DONE r34-r40: runs, health, tools, memory/context/policy/projects,
  retry, diff viewer, share export - all pushed.
- r41 client-local batch: PARTIAL LANDING (commit 7ae6ceaf) - status
  rows, risk badges, sparkline, activity strip, todos, expand done;
  sessions browser + run-detail inspector deferred per the brief's
  partial-delivery clause and re-scoped as wave r45 (in flight).
- r42 session-scoped model select: DONE both halves (this commit).
  TS-fidelity corrections: no scope inference anywhere in TS, Alt+P is
  the only session entry, /models opens default scope, /model bare is
  the TS-verbatim refusal.
- r43 client cleanup: DONE both halves (a3d3ab07). 11 surfaces, cargo
  359/359, PTY r43 30/30, transport 100/100, r45 regression PASS.
  /learned + /harness scores split out per R49 (record bodies never cross
  the wire; server mining required - r46).
- r44 revoke-agent: server wire half committed (ed634d8b + 1b78f8cf,
  transport 100/100 incl. retry-join + key-reuse); client half IN FLIGHT
  (subagent, overlay + PTY). reclassified wave candidate by R47 (supersedes the
  R32 administration-boundary line for this command); brief deepened
  with verified revocation semantics, queued after r42.

## TS-only permanently (administration boundary, R27)

doctor, init, login, logout, connect, providers administration,
conformance, hooks, mcp management, config detail, sources, role, deep
provider machinery, --import-provider, --once, subagent verify/cancel
machinery, attest (R38: no operator use case, deferred).

## Verification architecture

- Every wave verified in /tmp/nomo-verify (clean worktree) because the
  main tree's workbench is mid-surgery (see SESSION-HANDOFF blocker).
- Gates per wave: cargo test, transport tests, both tsc, cargo build,
  wave PTY driver, graph-check, byte-identical mirrors.
- Parallel battery: bounded concurrency 4, retry-once policy for
  harness-level PTY flakes; serial execution remains the defect authority.

## Known endgame blockers

1. pi surgery decision (SESSION-HANDOFF): the TS frontend in the main
   tree cannot run until the human decides resume/hand-complete/revert.
   Does not block the wave pipeline; blocks the final R32 criterion-1
   claim only if criterion evaluation requires the TS frontend alive.
2. Default-flip decision (R32 criterion 5): human gate, not mine.

## R32 criterion status (verified 2026-12-02 evening)

1. Operator-surface waves landed: in progress - r18-r40 complete and
   pushed; r41/r42/r43 landed; r44 server wire committed,
   client half in flight; r46 (learned-rules server-mined wire) audited
   and briefed, queued after r44; r45 landed earlier (w45).
   Remaining client-facing gap after r46: /settings viewer (r21) and
   mutation waves (r23 family) per the original audit ordering.
2. TS-only flag refusals: VERIFIED IMPLEMENTED in the committed tree.
   workspace-runner.ts (~line 1322) throws "--import-provider/--once is
   not supported by the experimental Rust frontend yet; use --frontend
   ts for this flag." --project and --skill are supported over the wire
   project offer. --help still needs the explicit direction line: audit
   at endgame finalization.
3. Deprecation window: not started - both frontends alive, the rust
   surface still experimental.
4. Wire version discipline: R0 protocol with wireSnapshot validation;
   mixed-version chains fail loudly through invalidProtocolMessage
   rejections. Satisfied by construction since r0.
5. Human flip decision: open, not mine.

## 2026-12-06 update

Accept mode landed in the Rust client: `Mode { Normal, Accept, Plan }`, Shift+Tab cycling, plan-mode restore of the previous mode, and the active mode in the status strip (commit ad7f9914). `cargo test` 376/376 and `cargo build` 4.50 s observed. Color themes and `/pet` remain product decisions, not hidden work.
