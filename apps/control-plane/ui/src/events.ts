import type { Row } from "./api";
/** A completed message is authoritative; streamed fragments are transient. */
export function transcriptEvents(source: readonly Row[]): Row[] {
  const result: Row[] = [];
  type PendingDelta = {
    kind: "answer" | "reasoning";
    text: string;
    at: string;
    seq: unknown;
  };
  let pending: PendingDelta[] = [];
  const appendDelta = (
    kind: PendingDelta["kind"],
    event: Row,
  ) => {
    const text = event.payload?.text ?? event.text ?? "";
    if (!text) return;
    const last = pending.at(-1);
    if (last?.kind === kind) {
      last.text += text;
      last.at = event.at;
      last.seq = event.seq;
    } else {
      pending.push({ kind, text, at: event.at, seq: event.seq });
    }
  };
  const flushPending = () => {
    for (const part of pending) {
      if (part.kind === "reasoning") {
        result.push({
          seq: "reasoning-stream-" + String(part.seq),
          kind: "assistant",
          type: "reasoning.delta",
          text: part.text,
          at: part.at,
          payload: { text: part.text, reasoning: true },
        });
      } else {
        result.push({
          seq: "stream-" + String(part.seq),
          kind: "assistant",
          text: part.text,
          at: part.at,
        });
      }
    }
    pending = [];
  };
  const tools = new Map<string, number>();
  for (const event of source) {
    if (event.type === "reasoning.delta") {
      appendDelta("reasoning", event);
      continue;
    }
    if (event.type === "message.delta") {
      appendDelta("answer", event);
      continue;
    }
    if (event.type === "run.status" || event.type === "usage.reported")
      continue;
    if (event.type === "message.completed") {
      // The completed answer supersedes its provisional text. Reasoning has
      // no completed counterpart in the wire contract, so those segments stay.
      pending = pending.filter((part) => part.kind !== "answer");
    }
    flushPending();
    const callId = event.payload?.callId;
    if (
      callId &&
      (event.type === "tool.started" || event.type === "tool.result")
    ) {
      const prior = tools.get(callId);
      const status =
        event.type === "tool.started"
          ? "requested"
          : event.payload?.result?.isError
            ? "failed"
            : "completed";
      if (prior !== undefined) {
        const previous = result[prior];
        result[prior] = {
          ...event,
          id: previous.id,
          seq: previous.seq,
          payload: { ...previous.payload, ...event.payload, status },
        };
        continue;
      }
      tools.set(callId, result.length);
      result.push({ ...event, payload: { ...event.payload, status } });
      continue;
    }
    result.push(event);
  }
  flushPending();
  return result;
}

export function usageSummary(source: Row[]) {
  const usage = [...source]
    .reverse()
    .find((event) => event.type === "usage.reported")?.payload;
  const number = (value: unknown) =>
    typeof value === "number" && Number.isFinite(value) ? value : null;
  return {
    inputTokens: number(usage?.prompt_tokens ?? usage?.input_tokens),
    outputTokens: number(usage?.completion_tokens ?? usage?.output_tokens),
    totalTokens: number(usage?.total_tokens),
    cost: number(usage?.cost),
  };
}

export function lastUserMessage(source: Row[]): Row | undefined {
  return [...source]
    .reverse()
    .find(
      (event) =>
        event.kind === "user" &&
        event.type !== "message.delta" &&
        typeof event.text === "string",
    );
}
