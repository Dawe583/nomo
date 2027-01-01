/**
 * Argument parsing for the nomo binary, with no imports at all.
 *
 * Split out of index.ts because that barrel re-exports the whole command
 * surface, which reaches node:sqlite through the runtime. The `--help` and
 * `--version` paths must not load a database engine: it made every help
 * invocation print node's SQLite experimental warning to stderr, and it made
 * "help without opening workspace data" untestable. A pure argv parser has no
 * business carrying that graph.
 */

export const COMMANDS = [
  "tui",
  "run",
  "classify",
  "feed",
  "watch",
  "approvals",
  "approve",
  "ledger",
  "replay",
  "recovery",
  "policy",
  "export",
  "attest",
  "taint",
  "verify",
  "agent",
  "doctor",
  "config",
  "init",
  "metrics",
  "update",
  "state",
  "harness",
  "goal",
  "schedule",
] as const;

export type Command = (typeof COMMANDS)[number];

/** One line per command. The type makes a new command without one a compile error. */
const SUMMARIES: Record<Command, string> = {
  tui: "open the terminal app (the default)",
  run: "run the MCP proxy in front of a tool server",
  classify: "show how a tool call or transcript would be classified",
  feed: "print ledger entries",
  watch: "follow ledger entries and pending approvals",
  approvals: "list calls waiting for a decision",
  approve: "approve or deny a waiting call",
  ledger: "ledger tools (ledger verify)",
  replay: "undo a recorded call from its snapshot",
  recovery: "install and run managed recovery",
  policy: "list, show or validate policies",
  export: "export the ledger",
  attest: "write a signed statement about a ledger",
  taint: "trace what a recorded call influenced",
  verify: "check a ledger's hash chain and signatures",
  agent: "run one agent task with a connected model",
  doctor: "check this machine's setup",
  config: "show the settings in force",
  init: "create the data directory",
  metrics: "summarise a ledger",
  update: "update an installed nomo",
  state: "show or migrate the data directory",
  harness: "review and measure agent harness changes",
  goal: "start, check or cancel a session goal",
  schedule: "manage scheduled prompts",
};

/** Usage for commands whose own parser does not answer --help. The others
 * (run, tui, harness, goal, schedule) print their own. */
const USAGE: Partial<Record<Command, string>> = {
  classify:
    "nomo classify --transcript <file> [--facts <file>]\nnomo classify --tool <id> [--facts <file>] [--fact k=v] [--args <json>]",
  feed: "nomo feed [--ledger <path>] [--follow] [--json]",
  watch:
    "nomo watch [--once] [--ledger <path>] [--workspace <name>] [--approvals-dir <dir>]",
  approvals: "nomo approvals [--dir <path>] [--json]",
  approve:
    "nomo approve <holdId> --by <actor> [--reason <text>] [--deny] [--dir <path>] [--json]",
  ledger: "nomo ledger verify --ledger <path>",
  replay:
    "nomo replay --ledger <path> --snapshot-dir <dir> --seq <n> [--dry-run] [--key <base64-spki>]\nnomo replay --list-connectors",
  recovery:
    "nomo recovery <action> --config <file>\nnomo recovery conformance [--adapter filesystem.managed]",
  policy: "nomo policy list | show <strict|balanced|dev> | validate <file>",
  export:
    "nomo export [--ledger <file> | --workspace <name>]\nnomo export --ledger <file> --state <dir> --bundle <dir>",
  taint: "nomo taint --ledger <dir> --seq <n> [--depth <n>] [--json]",
  agent: "nomo agent --model <id> [--prompt <task>]",
  doctor: "nomo doctor [--recovery-config <file>]\nnomo doctor init",
  config: "nomo config",
  init: "nomo init [--data-dir <path>] [--pin-verify-key] [--from-spki <base64-spki>]",
  update: "nomo update [--check] [--force]",
  state: "nomo state\nnomo state migrate [--home <path>] [--json]",
};

/** The top-level help text. */
export function helpText(): string {
  return [
    "usage: nomo [command] [options]",
    "",
    "Start here:",
    "  nomo            open the terminal app, then type /connect to add a model",
    "  nomo doctor     check this machine's setup",
    "",
    "Commands:",
    ...COMMANDS.map((name) => `  ${name.padEnd(11)}${SUMMARIES[name]}`),
    "",
    "nomo <command> --help   usage of one command",
    "nomo --version          installed version",
  ].join("\n");
}

/** Usage for `nomo <command> [subcommand] --help`, or undefined when the
 * invocation is not a help request or the command answers it itself. */
export function commandHelp(argv: readonly string[]): string | undefined {
  const [name, ...args] = argv;
  const last = args.at(-1);
  if (last !== "--help" && last !== "-h") return undefined;
  // `--prompt --help` is a value, not a request for help.
  if (args.slice(0, -1).some((arg) => arg.startsWith("-"))) return undefined;
  if (!(COMMANDS as readonly string[]).includes(name ?? "")) return undefined;
  const usage = USAGE[name as Command];
  if (usage === undefined) return undefined;
  const lines = usage.split("\n").map((line) => `  ${line}`);
  return [SUMMARIES[name as Command], "", "usage:", ...lines].join("\n");
}

/** A mistyped command is one edit or one swapped pair away from the real one. */
function nearest(name: string): Command | undefined {
  return COMMANDS.find((command) => {
    if (Math.abs(command.length - name.length) > 1) return false;
    let start = 0;
    while (start < name.length && name[start] === command[start]) start += 1;
    const a = name.slice(start);
    const b = command.slice(start);
    return (
      a.slice(1) === b.slice(1) ||
      a.slice(1) === b ||
      a === b.slice(1) ||
      (a[0] === b[1] && a[1] === b[0] && a.slice(2) === b.slice(2))
    );
  });
}

function unknownCommandHint(name: string): string {
  if (["connect", "login", "/connect", "/login"].includes(name))
    return "\nTo connect a model provider, run `nomo` and type /connect.";
  const match = nearest(name);
  return match === undefined
    ? "\nRun `nomo --help` to see what each one does."
    : `\nDid you mean \`nomo ${match}\`?`;
}

export type ParsedInvocation =
  | { ok: true; command: Command; args: string[] }
  | { ok: false; reason: string };

/** Running the installed `nomo` command with no subcommand opens the live TUI.
 * TUI flags may also follow the bare command; global help/version keep their
 * existing meanings. */
export function withDefaultTui(argv: readonly string[]): string[] {
  if (argv.length === 0) return ["tui"];
  if (
    argv[0]!.startsWith("-") &&
    !["--help", "-h", "--version", "-v"].includes(argv[0]!)
  )
    return ["tui", ...argv];
  return [...argv];
}

/**
 * Takes argv as a parameter rather than reading process.argv, so the parser is
 * testable and the process boundary stays in the bin entry point.
 */
export function parseInvocation(argv: readonly string[]): ParsedInvocation {
  const [name, ...args] = argv;
  if (name === undefined || name === "") {
    return {
      ok: false,
      reason: helpText(),
    };
  }
  if (!(COMMANDS as readonly string[]).includes(name)) {
    return {
      ok: false,
      reason: `unknown command ${JSON.stringify(name)}, expected one of ${COMMANDS.join(", ")}${unknownCommandHint(name)}`,
    };
  }
  return { ok: true, command: name as Command, args };
}
