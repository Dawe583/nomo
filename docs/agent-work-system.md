# Working on NOMO

1. Inspect the active checkout with Git and Worktrunk. Preserve other owners' work.
2. Use the assigned node in .nomo/work-state.json. Record scope, dependencies,
   expected evidence and when to stop. Keep one writer per path.
3. Reproduce the issue, make a focused change and run the relevant checks.
   For terminal changes include narrow widths, input handling and recovery.
4. Review the diff and record evidence without prompts, secrets or customer data.
   Run `node scripts/src/work-graph-check.mjs` after updating the graph.

The project requires no global skill packs or provider configuration for editing.
See [tooling](agent-tooling.md) for optional tools.
