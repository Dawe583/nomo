/**
 * NOMO names for the built-in tools that used to be spelled `void_*`.
 *
 * The old spellings are still on disk: in saved agent profiles, in operator
 * policy files, in recovery journals and in signed ledger records, which are
 * never rewritten. Everything that reads one of those, or accepts a tool name
 * from outside, resolves it here first.
 *
 * The list is explicit on purpose. A connector's own tool that happens to start
 * with `void_` is not ours and keeps its name.
 */
const RENAMED = [
  "workspace_list",
  "workspace_read",
  "workspace_write",
  "workspace_delete",
  "workspace_undo",
  "harness_add",
  "harness_forget",
  "subagent_spawn",
] as const;

const CURRENT_BY_LEGACY: ReadonlyMap<string, string> = new Map(
  RENAMED.map((name) => [`void_${name}`, `nomo_${name}`]),
);

/** The current spelling of a built-in tool name; any other name is unchanged. */
export function canonicalToolName(name: string): string {
  return CURRENT_BY_LEGACY.get(name) ?? name;
}
