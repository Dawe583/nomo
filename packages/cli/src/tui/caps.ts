import type { TerminalCapabilities } from "./types.ts";

export interface CapabilityStream {
  readonly isTTY?: boolean;
  readonly columns?: number;
  readonly rows?: number;
  getColorDepth?(): number;
}

const positive = (value: string | undefined): boolean =>
  value !== undefined && value !== "" && value !== "0";

export function detectCapabilities(
  env: Readonly<NodeJS.ProcessEnv> = process.env,
  stream: CapabilityStream = process.stdout,
): TerminalCapabilities {
  const graphics =
    env.TERM_PROGRAM === "ghostty" && env.TERM === "xterm-ghostty"
      ? { graphicsProtocol: "kitty" as const }
      : {};
  const columns = Math.max(40, stream.columns ?? 80);
  const rows = Math.max(12, stream.rows ?? 24);
  const tty = stream.isTTY === true;
  const dumb = env.TERM === "dumb";
  const ci = positive(env.CI);
  // NOMO_TUI_COLOR=0 is the explicit product override and wins over
  // FORCE_COLOR; otherwise NO_COLOR applies unless FORCE_COLOR is set.
  const noColor =
    env.NOMO_TUI_COLOR === "0" ||
    (positive(env.NO_COLOR) && !positive(env.FORCE_COLOR));

  if (!tty)
    return {
      interactive: false,
      ansi: false,
      colorDepth: 0,
      columns,
      rows,
      reason: "not-tty",
    };
  if (dumb)
    return {
      interactive: false,
      ansi: false,
      colorDepth: 0,
      columns,
      rows,
      reason: "dumb",
    };
  if (ci)
    return {
      interactive: false,
      ansi: false,
      colorDepth: 0,
      columns,
      rows,
      reason: "ci",
    };
  if (noColor)
    return {
      interactive: true,
      ansi: false,
      colorDepth: 0,
      columns,
      rows,
      reason: "no-color",
      ...graphics,
    };

  const reported = stream.getColorDepth?.() ?? 4;
  const colorDepth: 4 | 8 | 24 = reported >= 24 ? 24 : reported >= 8 ? 8 : 4;
  return {
    interactive: true,
    ansi: true,
    colorDepth,
    columns,
    rows,
    reason: "interactive",
    ...graphics,
  };
}
