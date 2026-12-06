# Pi surgery integration assessment, 2026-12-02

> Historical snapshot note (2026-12-06): the surgery described below was
> reverted by operator decision. The current tree is not parked in that state;
> this file is kept for the incident record only.

## What is parked in the main worktree

An interactive terminal agent (pid visible as `pi`, running since 20:19 on
ttys002) has uncommitted mid-flight surgery across 14 files:

- packages/cli/src/tui/workspace.ts: 16771 to 8356 lines (-10620/+2205).
  Large deletions: model picker machinery, settings panel rendering, connector
  contact state, session sections, composer height management. What remains
  keeps TUI_COMMANDS (incl. new /image), the Workspace class, roles.
- packages/workbench/src/index.ts: +387/-5449. Deleted methods include
  subscribe, recordHarnessReward, ledgerStatus, promoteHarnessProposal,
  startHarnessEval. Replacements are NOT present: nothing in the file exposes
  an event subscription surface, so the transport server cannot publish and
  every consumer of those methods fails at runtime and typecheck.
- packages/workbench/src/provider.ts: multimodal image input types reworked
  (ModelImageInput/ModelRolesV1 replaced by ImageMediaType/ModelImage).
- scripts/src/verify-tui-terminal.py: -1243/+289 lines.
- Eight test files in cli/tui and workbench heavily rewritten.

## State facts (verified)

- The tree does not typecheck: workspace-runner references harnessEval and
  promoteHarnessProposal, which no longer exist on Workbench.
- The transport test suite fails 0/61 at runtime (app.subscribe missing).
- No writes since 01:32; the process idles in kevent on a tty - it is an
  interactive session waiting for input nobody is giving it.

## What the surgery appears to aim at (inference, unverified)

Multimodal image input into chat plus a large restructure of the workbench
reactivity model. The scale of the deletions suggests a rewrite-in-place
approach that was interrupted roughly halfway: the new architecture is not
visible enough to complete without the author's intent.

## Options for the operator

1. Answer the pi session on ttys002 and let it finish. Then integrate its
   completed work with the verification battery as the gate.
2. Discard the tree state (git restore + clean). Cost: the multimodal work
   and the rewrite direction are lost; there is no recoverable spec for them.
3. Hand-completion by another agent. NOT recommended: the deleted surfaces
   (subscribe/harness methods) have no replacement design visible in the
   tree, so completion would be invention, not integration.

## Impact while parked

- TypeScript verification is impossible in the main tree; all wave work must
  verify in a clean worktree (recipe in AGENTS.local.md).
- The no-dash gate keeps exactly one violation: workspace.ts (pi-owned).
- Harness e2e, module-inventory and env-var-truth gates fail for pi reasons
  only; they heal whichever way the surgery resolves.
