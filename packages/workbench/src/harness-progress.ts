/**
 * Before and after your first approved lesson, counted from what you did.
 *
 * The signals are the ones everyday use already leaves: a reply you corrected
 * in chat, and a tool call that was refused. This is a count, not an
 * experiment: tasks differ between the two sides, so it shows a direction at
 * most, and it says so.
 */
import { correctionText } from "./chat-corrections.ts";

/** Below this many replies on a side, a rate is noise. */
export const PROGRESS_MIN_REPLIES = 20;

type Event = { readonly kind: string; readonly text: string; readonly at: string };
type Record_ = { readonly body: unknown };

export type ProgressSide = {
  readonly replies: number;
  readonly corrected: number;
  readonly calls: number;
  readonly refused: number;
};

export type Progress = {
  readonly firstLessonAt: string | null;
  readonly before: ProgressSide;
  readonly after: ProgressSide;
};

export function measureProgress(
  conversations: readonly (readonly Event[])[],
  chains: readonly (readonly Record_[])[],
): Progress {
  const records = chains.flat().map((entry) => entry.body as Record<string, unknown>);
  const at = (value: unknown) => (typeof value === "string" ? value : "");
  const firstLessonAt =
    records
      .filter((body) => body.decision === "proposal:activated")
      .map((body) => at(body.at))
      .filter(Boolean)
      .sort()[0] ?? null;
  const side = () => ({ replies: 0, corrected: 0, calls: 0, refused: 0 });
  const before = side();
  const after = side();
  const of = (when: string) => (firstLessonAt !== null && when >= firstLessonAt ? after : before);
  for (const events of conversations) {
    // A reply counts once you have answered it: that is when a correction
    // could have happened.
    let replied: string | null = null;
    for (const event of events) {
      if (event.kind === "assistant") replied = event.at;
      else if (event.kind === "user" && replied !== null) {
        const bucket = of(replied);
        bucket.replies += 1;
        if (correctionText(event.text, true)) bucket.corrected += 1;
        replied = null;
      }
    }
  }
  for (const body of records) {
    const decision = at(body.decision);
    const refused = decision.startsWith("deny") || decision === "hold:denied";
    if (!refused && decision !== "hold:approved" && decision !== "execute:completed") continue;
    // An approved hold also writes its completion, so it is counted there.
    if (decision === "hold:approved") continue;
    const bucket = of(at(body.at));
    bucket.calls += 1;
    if (refused) bucket.refused += 1;
  }
  return { firstLessonAt, before, after };
}

export function progressText(progress: Progress): string {
  const rate = (part: number, whole: number) =>
    whole === 0 ? "none yet" : `${part} of ${whole} (${Math.round((part / whole) * 100)}%)`;
  const line = (label: string, side: ProgressSide) =>
    `${label}: corrected ${rate(side.corrected, side.replies)}, refused calls ${rate(side.refused, side.calls)}`;
  if (progress.firstLessonAt === null)
    return [line("So far", progress.before), "No lesson approved yet, so there is nothing to compare."].join("\n");
  const thin = Math.min(progress.before.replies, progress.after.replies) < PROGRESS_MIN_REPLIES;
  return [
    `First approved lesson: ${progress.firstLessonAt.slice(0, 10)}`,
    line("Before", progress.before),
    line("After", progress.after),
    thin
      ? `Under ${PROGRESS_MIN_REPLIES} replies on a side: too few to compare.`
      : "A count of your own use, not proof the lessons caused it.",
  ].join("\n");
}
