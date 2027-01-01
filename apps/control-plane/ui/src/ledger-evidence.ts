/**
 * Readable evidence for one ledger record (spec A.4.1, record drawer).
 *
 * The helper only reads fields the feed returned and formats them for
 * display. It never classifies, evaluates policy or verifies anything, and it
 * never reads credential fields. A field the record does not carry is reported as
 * not recorded, never filled in with a default.
 */
import type { Row } from "./api.ts";

export type EvidenceValue = {
  /** Display text. Empty when the field was not recorded. */
  readonly text: string;
  readonly recorded: boolean;
};

export type LedgerEvidence = {
  readonly klass: EvidenceValue;
  readonly decision: EvidenceValue;
  readonly tool: EvidenceValue;
  readonly at: EvidenceValue;
  readonly argsDigest: EvidenceValue;
  readonly captureDigest: EvidenceValue;
  readonly digest: EvidenceValue;
  readonly prevDigest: EvidenceValue;
  readonly keyId: EvidenceValue;
  /** Operator decision latency, formatted, when the record measured one. */
  readonly approvalTime: EvidenceValue;
  /** False when the record makes no attribution claim at all. */
  readonly attributed: boolean;
  readonly policyDigest: EvidenceValue;
  readonly ruleIndex: EvidenceValue;
  readonly ruleRationale: EvidenceValue;
  readonly modelId: EvidenceValue;
  readonly requestDigest: EvidenceValue;
  /** The earlier record this record claims to invert, when it names one. */
  readonly reversal:
    { readonly seq: number; readonly digest: string } | undefined;
};

const MISSING: EvidenceValue = { text: "", recorded: false };

function str(value: unknown): EvidenceValue {
  return typeof value === "string" && value.trim() !== ""
    ? { text: value, recorded: true }
    : MISSING;
}

function obj(value: unknown): Row | undefined {
  return typeof value === "object" && value !== null && !Array.isArray(value)
    ? (value as Row)
    : undefined;
}

/** Milliseconds as recorded, with a seconds reading for longer waits. */
export function formatApprovalMs(value: unknown): EvidenceValue {
  if (typeof value !== "number" || !Number.isFinite(value) || value < 0)
    return MISSING;
  const ms = Math.round(value);
  return {
    text: ms >= 1000 ? `${ms} ms (${(ms / 1000).toFixed(1)} s)` : `${ms} ms`,
    recorded: true,
  };
}

/** Short digest for dense display; the full value stays in the title. */
export function shortDigest(value: string, length = 16): string {
  return value.length > length ? value.slice(0, length) + "…" : value;
}

export function ledgerEvidence(row: Row | undefined): LedgerEvidence {
  const r = obj(row) ?? {};
  const attribution = obj(r.attribution);
  const rule = obj(attribution?.rule);
  const reversalRaw = obj(r.reversal);
  const reversalSeq = reversalRaw?.seq;
  const reversal =
    reversalRaw &&
    typeof reversalSeq === "number" &&
    Number.isSafeInteger(reversalSeq) &&
    reversalSeq >= 1
      ? {
          seq: reversalSeq,
          digest:
            typeof reversalRaw.digest === "string" ? reversalRaw.digest : "",
        }
      : undefined;
  const ruleIndex =
    rule && typeof rule.index === "number" && Number.isSafeInteger(rule.index)
      ? { text: String(rule.index), recorded: true }
      : MISSING;
  return {
    klass: str(r.klass),
    decision: str(r.decision),
    tool: str(r.tool),
    at: str(r.at),
    argsDigest: str(r.argsDigest),
    captureDigest: str(r.captureDigest),
    digest: str(r.digest).recorded ? str(r.digest) : str(r.hash),
    prevDigest: str(r.prevDigest).recorded
      ? str(r.prevDigest)
      : str(r.prev_hash),
    keyId: str(r.keyId).recorded ? str(r.keyId) : str(r.key_id),
    approvalTime: formatApprovalMs(r.approvalMs),
    attributed: attribution !== undefined,
    policyDigest: str(attribution?.policyDigest),
    ruleIndex,
    ruleRationale: str(rule?.rationale),
    modelId: str(attribution?.modelId),
    requestDigest: str(attribution?.requestDigest),
    reversal,
  };
}
