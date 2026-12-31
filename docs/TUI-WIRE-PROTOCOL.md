# TUI wire protocol (R0 NDJSON)

The contract between `packages/workbench/src/tui-transport-server.ts` (the
server, stdio-framed over the in-process workbench) and frontends such as
the production Rust client in `packages/tui-rs`. The normative source is
`tui-protocol.ts`, this document is the orientation layer. Where they
disagree, the code wins.

## Shape

- One JSON object per line in both directions. Server → client messages
  arrive on the client's stdin; client → server intents leave on stdout.
- Protocol version: `TUI_PROTOCOL_VERSION = 1`. The initial snapshot is the
  only version negotiation, a mismatched client refuses rather than guesses.
- UTF-8 framing: input decodes through a StringDecoder so multi-byte
  characters split across pipe chunks cannot corrupt operator text.
- Input cap: intent bytes without a newline are bounded
  (`TUI_WIRE_INPUT_MAX_BYTES`, defined in the transport server); overflow closes the connection after one
  best-effort diagnostic, mirroring the paste-cap discipline.

## Message families

Server → client:

| type | meaning |
|---|---|
| `snapshot` | full state projection; the reset surface for any doubt |
| `transcript.appended` | incremental rows since the snapshot |
| `transcript.paged` | answer to a paging intent, honest absence markers |
| `approval.changed` | approval hold lifecycle |
| `provider.changed` | provider status transitions |
| `session.updated` / `session.branched` | session metadata + branch events |
| `session.compact-result` / `session.export-result` | mutation outcomes |
| `harness.admin-result` | pending harness proposals in full, after a list or decision |
| `workspace.document-content` | document read result |
| `workspace.recovery-plan-result` / `recovery-outcome` / `recovery-status-result` | recovery answers |
| `workspace.undo-preview` / `undo-result` | undo preview + application outcome |
| `intent.accepted` / `intent.rejected` | idempotency-key verdicts |
| `diagnostic` | server-side defect surfacing honestly |

Client → server:

| type | meaning |
|---|---|
| `prompt.submit` | operator prompt |
| `run.stop` | stop the active run |
| `approval.decide` / `project.decide` | hold decisions |
| `session.create` / `session.select` / `session.patch` / `session.branch` / `session.compact` / `session.export` | session lifecycle |
| `harness.admin` | progress report, list, approve or reject harness proposals; approve and reject name the full digest |
| `settings.patch` | harness settings writes |
| `workspace.document-read` / `document-edit` / `undo` / `recovery-plan` / `recovery-apply` / `recovery-status` | document + recovery mutations |
| `palette.execute` / `view.select` | navigation |
| transcript paging intents | bounded window reads |

## Honesty invariants

- **Absent is not zero.** Panels print `n/a`/unmeasured for absent data;
  no fabricated counts anywhere.
- **Idempotency keys name exactly one mutation.** Completion caches are
  payload-identity-bound: a key reused for a different payload rejects with
  reuse wording; the same payload retries with the recorded outcome.
  In-flight joins close the concurrent same-key window: payload identity is
  recorded synchronously before the first await, matching concurrent
  arrivals join the single execution.
- **Snapshot is the reset surface.** Any doubt, session switch, sequence
  regression, paging gap, approval vanish, resolves by a fresh full
  snapshot, never by guessing. Snapshot-only surfaces (usage/ledger/
  documents) ride a `lastXJson` republish comparison so async server caches
  converge into the next publish.
- **Never a second mutation.** Export `wx` makes duplicates real artifacts;
  document edits are revision-gated; undo re-verifies the confirmed digest
  before applying.

## Verification

`node --test packages/workbench/src/tui-transport-server.test.ts` (61
tests, concurrency proofs RED-verified) plus both tsc invocations ,
`node --test` does not typecheck. End-to-end: the PTY battery
`scripts/rust-tui-pty/final_battery.sh` exercises the production chain.
