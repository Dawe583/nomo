---
description: "Use native NOMO harness delegation features with the active harness defaults"
---

# NOMO harness delegation

Keep the selected harness's native tools, subagents, teammates, and delegation
features available at their normal project-permitted level. Spawn subagents only
when the user explicitly asks. A session may use up to five active subagents;
follow any lower native runtime limit, and do not claim this skill enforces a
hard cap by itself. Route work through the active graph, preserve existing
worktrees and dirty files, and coordinate shared file writes through explicit
ownership. The primary agent integrates work and verifies evidence.

Independent graph nodes may proceed concurrently when source paths are disjoint
and no real dependency exists. Do not wait for another harness to finish
unrelated work. Hand off through the designated graph without granting multiple
writers to that graph file. Reuse the assigned worktree; do not use detached
runs to bypass graph ownership, approvals, or native limits.

User-authorized parallel child work on one task appears in the canonical graph
as `parallel.assignments` under the parent node, bounded by a task-scoped
`parallel.authorization` and validated by `scripts/src/work-graph-check.mjs`;
see `docs/agent-work-system.md`. Each child records its owner, goal, paths,
verifier, resource limit and stop condition, and concurrent children never
share a write path unless a dependency orders them.
