/**
 * Pending harness proposals as the Rust TUI shows them.
 *
 * Every edit is rendered in full, because the operator approves what is on
 * screen. A proposal too large to show whole is listed but marked, and cannot
 * be approved from this surface.
 */
export const TUI_HARNESS_MAX_ITEMS = 20;
export const TUI_HARNESS_MAX_LINES = 200;
export const TUI_HARNESS_MAX_LINE = 500;

export type TuiHarnessItem = {
  readonly digest: string;
  readonly complete: boolean;
  readonly lines: readonly string[];
};

type Pending = {
  readonly digest: string;
  readonly summary: string;
  readonly profileReviewText?: string;
  readonly skillReviewText?: string;
  readonly proposal: {
    readonly edits: readonly {
      readonly action: string;
      readonly kind: string;
      readonly id?: string;
      readonly title?: string;
      readonly content?: string;
      readonly promptAddendum?: string;
      readonly profile?: unknown;
    }[];
  };
};

/** Terminal control and direction-override characters never reach the screen. */
const visible = (text: string) => text.replace(/[\p{Cc}\p{Cf}]/gu, "?");

export function harnessItems(pending: readonly Pending[]): TuiHarnessItem[] {
  // Newest last on the chain, newest first on screen.
  return [...pending].reverse().slice(0, TUI_HARNESS_MAX_ITEMS).map((item) => {
    const text = [
      item.summary,
      ...item.proposal.edits.flatMap((edit) => [
        `${edit.action} ${edit.kind}${edit.id ? ` ${edit.id}` : ""}${edit.title ? `: ${edit.title}` : ""}`,
        edit.content ?? "",
        edit.promptAddendum ?? "",
        edit.profile === undefined ? "" : JSON.stringify(edit.profile, null, 2),
      ]),
      item.profileReviewText ?? "",
      item.skillReviewText ?? "",
    ];
    const lines: string[] = [];
    for (const part of text)
      for (const line of part.split("\n")) {
        const clean = visible(line);
        for (let at = 0; at < clean.length; at += TUI_HARNESS_MAX_LINE)
          lines.push(clean.slice(at, at + TUI_HARNESS_MAX_LINE));
      }
    return {
      digest: item.digest,
      complete: lines.length <= TUI_HARNESS_MAX_LINES,
      lines: lines.slice(0, TUI_HARNESS_MAX_LINES),
    };
  });
}
