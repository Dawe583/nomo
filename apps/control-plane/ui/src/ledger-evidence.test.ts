import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

import {
  formatApprovalMs,
  ledgerEvidence,
  shortDigest,
} from "./ledger-evidence.ts";

test("evidence reads class, digests, approval time and key from the feed row", () => {
  const e = ledgerEvidence({
    seq: 7,
    tool: "fs.write",
    klass: "r2",
    decision: "hold",
    at: "2026-12-30T10:00:00.000Z",
    argsDigest: "a".repeat(64),
    captureDigest: "b".repeat(64),
    digest: "c".repeat(64),
    prev_hash: "d".repeat(64),
    key_id: "ed25519:01ab",
    approvalMs: 2500,
  });
  assert.equal(e.klass.text, "r2");
  assert.equal(e.decision.text, "hold");
  assert.equal(e.argsDigest.text, "a".repeat(64));
  assert.equal(e.captureDigest.text, "b".repeat(64));
  assert.equal(e.digest.text, "c".repeat(64));
  assert.equal(e.prevDigest.text, "d".repeat(64));
  assert.equal(e.keyId.text, "ed25519:01ab");
  assert.equal(e.approvalTime.text, "2500 ms (2.5 s)");
});

test("missing fields are not recorded, never defaulted", () => {
  const e = ledgerEvidence({ seq: 1, hash: "e".repeat(64) });
  for (const field of [
    e.klass,
    e.argsDigest,
    e.captureDigest,
    e.prevDigest,
    e.keyId,
    e.approvalTime,
    e.policyDigest,
  ]) {
    assert.equal(field.recorded, false);
    assert.equal(field.text, "");
  }
  assert.equal(e.digest.text, "e".repeat(64), "hash stands in for digest");
  assert.equal(e.attributed, false);
  assert.equal(e.reversal, undefined);
  assert.equal(ledgerEvidence(undefined).attributed, false);
});

test("attribution distinguishes no claim, no rule and a named rule", () => {
  assert.equal(ledgerEvidence({ seq: 1 }).attributed, false);
  const noRule = ledgerEvidence({
    seq: 2,
    attribution: { policyDigest: "f".repeat(64) },
  });
  assert.equal(noRule.attributed, true);
  assert.equal(noRule.policyDigest.text, "f".repeat(64));
  assert.equal(noRule.ruleIndex.recorded, false);
  assert.equal(noRule.modelId.recorded, false);
  const ruled = ledgerEvidence({
    seq: 3,
    attribution: {
      policyDigest: "f".repeat(64),
      modelId: "model-x",
      requestDigest: "1".repeat(64),
      rule: { index: 0, rationale: "writes need review" },
    },
  });
  assert.equal(ruled.ruleIndex.text, "0", "rule index 0 is a real rule");
  assert.equal(ruled.ruleRationale.text, "writes need review");
  assert.equal(ruled.modelId.text, "model-x");
  assert.equal(ruled.requestDigest.text, "1".repeat(64));
  assert.equal(
    ledgerEvidence({ seq: 4, attribution: "broken" }).attributed,
    false,
  );
});

test("reversal reference names the inverted record by seq and digest", () => {
  const e = ledgerEvidence({
    seq: 9,
    reversal: { seq: 4, digest: "9".repeat(64) },
  });
  assert.deepEqual(e.reversal, { seq: 4, digest: "9".repeat(64) });
  for (const bad of [null, "x", { seq: 0 }, { seq: 1.5 }, { digest: "a" }])
    assert.equal(ledgerEvidence({ reversal: bad }).reversal, undefined);
});

test("approval time formats only finite non-negative numbers", () => {
  assert.equal(formatApprovalMs(0).text, "0 ms");
  assert.equal(formatApprovalMs(850).text, "850 ms");
  assert.equal(formatApprovalMs(12000).text, "12000 ms (12.0 s)");
  for (const bad of [undefined, null, -1, NaN, Infinity, "5"])
    assert.equal(formatApprovalMs(bad).recorded, false);
  assert.equal(shortDigest("abcdef", 16), "abcdef");
  assert.equal(shortDigest("a".repeat(20), 16), "a".repeat(16) + "…");
});

test("the record drawer renders evidence and never a decision token", () => {
  const detail = readFileSync(
    new URL("./ledger-detail.tsx", import.meta.url),
    "utf8",
  );
  assert.match(detail, /<LedgerEvidenceSection row=\{row\} \/>/);
  assert.match(detail, /"nezaznamenáno", "not recorded"/);
  assert.doesNotMatch(detail, /decisionToken/);
  const helper = readFileSync(
    new URL("./ledger-evidence.ts", import.meta.url),
    "utf8",
  );
  assert.doesNotMatch(helper, /decisionToken|\.token\b/);
});
