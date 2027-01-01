/**
 * The CLI approval channel, WP-05. Renders the hold queue to the
 * operator and turns keypresses into releases.
 *
 * The channel is deliberately dumb: it sees the queue through the same
 * list() everyone else does and it resolves through the same resolve()
 * everyone else does, so the approvals surface cannot invent policy of
 * its own. What it owns is the conversation with the human: what a held
 * call looks like on screen and which key decides it.
 */

import type { HoldQueue, HeldCall, Release } from "../hold.ts";

export type ApprovalView = {
  /** The rendered lines, ready for the terminal, no ANSI of its own. */
  readonly lines: readonly string[];
  /** The held ids in display order, so a keypress maps to a row. */
  readonly ids: readonly string[];
};

// A y or n on a held write is a decision about specific values, so the screen
// must carry them: an operator who approves `aws.s3.object.delete` without
// seeing the key approves a key name they never read. Secrets are redacted
// before the row is ever a string, because string patterns over serialised
// JSON miss every shape the serialiser changes: array values, nested objects,
// and the escaping of quoted headers all defeated the pattern matching that
// used to run after stringify. The walk is structural first - a value under a
// key that names a credential is redacted whole, whatever shape it has - and
// lexical second, for the credential shapes that hide inside a plain string:
// URI userinfo, bearer tokens, authorization headers and key=value forms.
// What cannot be recognised is not claimed to be redacted: a secret the
// operator pasted into a generically named field is theirs to see, and long
// payloads are bounded so one oversized argument cannot scroll the queue past
// the prompt.

/**
 * A key whose value is credential material whatever shape the value has.
 * Substring matching is deliberate - `apiKey`, `api_key` and `api-key` are
 * the same secret - and plain `key` is absent because S3 object keys are
 * exactly what the operator must read. Over-redaction costs a glance, under-
 * redaction costs a credential.
 */
const keyIsSensitive = (key: string): boolean => {
  const flattened = key.toLowerCase().replace(/[-_]/g, "");
  return [
    "password", "passwd", "passphrase", "pwd", "secret", "token",
    "credential", "authorization", "apikey", "privatekey",
  ].some((part) => flattened.includes(part));
};

// Lexical redaction inside a single string, ordered so the longest credential
// shapes go first: URI userinfo, then a bearer token, then what is left of an
// authorization header, then key=value forms. Bearer runs before the header
// pattern so the token is already gone when the header match consumes its
// first word - the ordering bug that used to leave the token half-eaten and
// fully visible.
const redactInline = (value: string): string =>
  value
    .replace(/([a-zA-Z][a-zA-Z0-9+.-]*:\/\/)[^/\s:]*:[^@\s/]+@/g, "$1[redacted]@")
    // A token alone in the userinfo position is still a credential.
    .replace(/([a-zA-Z][a-zA-Z0-9+.-]*:\/\/)[^/\s:@?#[\]]+@/g, "$1[redacted]@")
    .replace(/\b(Bearer)\s+[^\s"']+/gi, "$1 [redacted]")
    // The scheme word is not the secret; the credential after it is.
    .replace(
      /(Authorization:\s*)(?:(?:Basic|Bearer|Token|ApiKey)\s+)?[^\s"']+/gi,
      "$1[redacted]",
    )
    .replace(
      /\b((?:token|key|password|passwd|secret|pwd|passphrase|credential|api[-_]?key)=)(\S+)/gi,
      "$1[redacted]",
    );

/**
 * Builds a redacted copy; the held arguments are never mutated. A sensitive
 * key redacts its whole subtree, array values included, before any shape the
 * serialiser would have hidden them in can exist.
 */
const redactValue = (key: string | undefined, value: unknown): unknown => {
  if (key !== undefined && keyIsSensitive(key)) return "[redacted]";
  if (typeof value === "string") return redactInline(value);
  if (Array.isArray(value))
    return value.map((item) => redactValue(undefined, item));
  if (value !== null && typeof value === "object")
    return Object.fromEntries(
      Object.entries(value as Record<string, unknown>).map(([k, v]) => [
        k,
        redactValue(k, v),
      ]),
    );
  return value;
};

const renderArgs = (args: Readonly<Record<string, unknown>>): string => {
  if (Object.keys(args).length === 0) return "";
  const redacted = Object.fromEntries(
    Object.entries(args).map(([key, value]) => [key, redactValue(key, value)]),
  );
  const bounded = JSON.stringify(redacted).slice(0, 200);
  const ellipsis = bounded.length === 200 ? "..." : "";
  return ` args ${bounded}${ellipsis}`;
};

export function renderHold(call: HeldCall, index: number, now: number): string {
  const left = Math.max(0, Math.round((call.expiresAt - now) / 1000));
  const radius = call.blastRadius === undefined ? "unknown" : `${call.blastRadius}`;
  const reason = call.rationale === undefined ? "" : `: ${call.rationale}`;
  return `[${index}] ${call.id} ${call.tool} (${call.klass}, ${radius} touched) ${left}s left${reason}${renderArgs(call.args)}`;
}

/** The whole queue as one view, oldest first, because that is the order they expire. */
export function renderQueue(queue: HoldQueue, now = Date.now()): ApprovalView {
  const calls = [...queue.list()].sort((a, b) => a.heldAt - b.heldAt);
  const lines = calls.map((call, index) => renderHold(call, index, now));
  return { lines, ids: calls.map((call) => call.id) };
}

/**
 * A keypress to a release. Only the explicit keys decide: y approves, n
 * denies, everything else is a no-op that returns null, because an
 * unrecognised key must never fall through to a default decision.
 */
export function keyToRelease(key: string, by = "cli"): Release | null {
  if (key === "y") return { kind: "approved" };
  if (key === "n") return { kind: "denied", by };
  return null;
}

/**
 * Applies a keypress to a view row. Returns false when the row is gone or
 * the key decides nothing, so the caller can keep rendering without
 * special cases.
 */
export function decideKeypress(
  queue: HoldQueue,
  view: ApprovalView,
  key: string,
  row: number,
): boolean {
  const id = view.ids[row];
  if (id === undefined) return false;
  const release = keyToRelease(key);
  if (release === null) return false;
  return queue.resolve(id, release);
}
