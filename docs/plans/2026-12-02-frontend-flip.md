# Frontend flip plan: rust becomes the default TUI, 2026-12-02

Status: EXECUTED 2026-12-03 — operator chose flip-now with surgery revert; mechanics verified end-to-end (default rust boot, --once notice path, explicit refusal), TS deprecation horizon runs one release cycle. The flip is a one-line default change with a
large blast radius, so it waits for two preconditions listed below. This
document exists so the flip itself is a ten-minute operation when approved.

## Current state (verified this date)

- `nomo tui` defaults to `--frontend ts`; `--frontend rust` is opt-in.
- The rust client reached read+mutation parity across waves r0-r32: transcript,
  composer, approvals, sessions, documents with diffs, undo, ledger, usage,
  settings view and patch, export, queue, recovery surface, model picker,
  project offer, keybinding reference. PTY drivers r18-r32 plus narrow cover
  every surface end to end on the production chain.
- cargo 209/209, transport server 61/61, both typechecks exit 0 (verified in a
  clean worktree at HEAD).

## Honest gap list (TS-only, by design or by deferral)

By design (stays TypeScript, documented in the protocol boundary plan):
- `--import-provider` (deep provider import machinery)
- `--once` (non-interactive single-shot mode)

By deferral (rust does not render them; none blocks daily operation):
- NIB pet and pet dock placement
- Theme/motion selection beyond the environment configuration the crate reads
- Visual snapshot gallery (`/gallery` parity frames) - a developer surface
- Mouse transcript scrolling polish beyond the implemented wheel support

Unverifiable today, must re-verify at flip time:
- Whatever the concurrent workbench surgery lands. The flip review must run
  the full battery against the merged tree, not against this document's date.

## Flip mechanics (when approved)

1. `packages/cli/src/tui/workspace-runner.ts`: default `frontend` becomes
   `"rust"`; `--frontend ts` stays as the explicit fallback.
2. `--once` and `--import-provider` keep forcing the TypeScript path with a
   printed notice regardless of the default, since rust does not implement
   them; the notice is the honest surface, not a silent fallback.
3. If the rust binary is missing, the launcher error already prints the build
   command; add "or run with --frontend ts" to that notice.
4. Update docs: HANDBOOK.md, HANDBOOK.cs.md, TUI-WORKSPACE.md, README install
   section (cargo build step becomes part of setup), SESSION-HANDOFF.
5. Deprecation horizon for the TypeScript frontend: after one release cycle
   with rust as default and no severity-one regression reports, the TS
   interactive frontend may be retired; `--once`/`--import-provider` internals
   stay because they are not the interactive surface.

## Verification gate at flip time (all required)

- final_battery.sh PASS in a clean worktree of the merge result
- cargo test offline 209+/209+, fmt clean
- both typechecks exit 0
- handbook gate 14/14 or better after doc updates
- one interactive smoke by a human operator (boot, send, approve, quit)

## Rollback

The flip is one line plus docs. Rollback is reverting the default; no data,
protocol or ledger change is involved, so there is nothing to migrate back.

## Deprecation horizon clock (added 2026-12-04)
The clock starts when the human interactive smoke (boot, send, approve, quit
on the default rust frontend in a real terminal) is recorded as passed in
`docs/SESSION-HANDOFF.md` together with the date. One release cycle later,
absent severity-one regression reports against the rust surface, the TS
interactive frontend may be retired. `--once` and `--import-provider`
internals are not part of the retired surface; the deprecation notice added
in 9ca9386c already says so on every TS interactive boot. Severity-one
regressions reset the clock: each one restarts the cycle from its fix date.
