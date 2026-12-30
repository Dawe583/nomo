export type RClass = "R0" | "R1" | "R2" | "R3";
export type Verdict = "ALLOW" | "HOLD" | "DENY";

export interface LedgerEntry {
  seq: number;
  id: string;
  timestamp: string;
  agent: string;
  tool: string;
  target: string;
  rClass: RClass;
  verdict: Verdict;
  blastRadius: string;
  prevHash: string;
  bodyDigest: string;
  ed25519Sig: string;
  policyDigest: string;
  args: Record<string, unknown>;
  note: string;
}

export interface PendingHold {
  id: string;
  createdAt: string;
  expiresIn: string;
  agent: string;
  tool: string;
  target: string;
  rClass: RClass;
  blastRadius: string;
  reason: string;
  operationDigest: string;
  policyDigest: string;
  scope: string;
  payload: string;
  status: "pending" | "approved" | "denied";
}

export interface PolicyRule {
  id: string;
  rClass: RClass;
  match: string;
  threshold: string;
  action: Verdict;
  precondition: string;
}

export interface ReplaySnapshot {
  id: string;
  ledgerSeq: number;
  capturedAt: string;
  connector: "postgres" | "s3";
  target: string;
  rClass: RClass;
  driftStatus: "clean" | "drifted";
  driftDetail: string;
  consentDigest: string;
  beforeSummary: string;
  afterSummary: string;
  replayed: boolean;
}

export const MOCK_PUBLIC_KEY_SPKI =
  "MCowBQYDK2VwAyEAz8kN4vQ2pL9wR1xT6mH3cJ5fB0yU7eK8nA4dV2sG9qM=";

export const INITIAL_LEDGER: LedgerEntry[] = [
  {
    seq: 148,
    id: "ldg_0148",
    timestamp: "2026-12-30 16:34:12 CET",
    agent: "claude-code/local-dev",
    tool: "postgres.execute_write",
    target: "postgres://void_demo/orders",
    rClass: "R3",
    verdict: "HOLD",
    blastRadius: "2 rows",
    prevHash: "sha256:c18a9e44b701...8e21",
    bodyDigest: "sha256:6d81b3f9a2c4...09fa",
    ed25519Sig: "ed25519:4f9a1c...d83b",
    policyDigest: "sha256:3b19e0f2c4a1...77e2",
    args: { sql: "DELETE FROM orders WHERE id IN (17, 23);", ids: [17, 23] },
    note: "Held by default policy — fixture classifies target table delete as R3.",
  },
  {
    seq: 147,
    id: "ldg_0147",
    timestamp: "2026-12-30 16:31:48 CET",
    agent: "claude-code/local-dev",
    tool: "postgres.execute_write",
    target: "postgres://void_demo/orders",
    rClass: "R1",
    verdict: "DENY",
    blastRadius: "41,883 rows",
    prevHash: "sha256:7a02f1bc3e50...19c4",
    bodyDigest: "sha256:c18a9e44b701...8e21",
    ed25519Sig: "ed25519:81b2e4...a01f",
    policyDigest: "sha256:3b19e0f2c4a1...77e2",
    args: { sql: "DELETE FROM orders WHERE status = 'draft';" },
    note: "Operator denied bulk purge exceeding 100-row R1 auto-allow limit.",
  },
  {
    seq: 146,
    id: "ldg_0146",
    timestamp: "2026-12-30 16:28:05 CET",
    agent: "ops-agent/staging",
    tool: "s3.put_object",
    target: "s3://nomo-artifacts/releases/v1.0.1.json",
    rClass: "R1",
    verdict: "ALLOW",
    blastRadius: "1 object (14 KiB)",
    prevHash: "sha256:5e41d0a8c912...66b0",
    bodyDigest: "sha256:7a02f1bc3e50...19c4",
    ed25519Sig: "ed25519:22c9f1...9b4e",
    policyDigest: "sha256:3b19e0f2c4a1...77e2",
    args: { bucket: "nomo-artifacts", key: "releases/v1.0.1.json", versioning: true },
    note: "Auto-allowed R1 write with encrypted S3 before-image captured.",
  },
  {
    seq: 145,
    id: "ldg_0145",
    timestamp: "2026-12-30 16:19:33 CET",
    agent: "ops-agent/staging",
    tool: "s3.put_bucket_policy",
    target: "s3://nomo-artifacts",
    rClass: "R2",
    verdict: "HOLD",
    blastRadius: "Bucket ACL",
    prevHash: "sha256:1b98e7f4a203...3f10",
    bodyDigest: "sha256:5e41d0a8c912...66b0",
    ed25519Sig: "ed25519:9d04a2...c712",
    policyDigest: "sha256:3b19e0f2c4a1...77e2",
    args: { bucket: "nomo-artifacts", statement: "AllowReadPublicReleases" },
    note: "Mitigable-only ACL mutation paused for operator review.",
  },
  {
    seq: 144,
    id: "ldg_0144",
    timestamp: "2026-12-30 16:12:09 CET",
    agent: "codex-runner/local",
    tool: "git.create_branch",
    target: "repo://Dawe583/nomo",
    rClass: "R0",
    verdict: "ALLOW",
    blastRadius: "1 ref",
    prevHash: "sha256:0a44c2d1e890...4a77",
    bodyDigest: "sha256:1b98e7f4a203...3f10",
    ed25519Sig: "ed25519:7c31b8...1e90",
    policyDigest: "sha256:3b19e0f2c4a1...77e2",
    args: { branch: "pixel/web-ui-landing", base: "main" },
    note: "Direct inverse exists (git branch -d). Allowed with signed ledger.",
  },
  {
    seq: 143,
    id: "ldg_0143",
    timestamp: "2026-12-30 16:04:51 CET",
    agent: "unknown-mcp-client",
    tool: "stripe.issue_refund",
    target: "stripe://live/ch_3Qx8...",
    rClass: "R3",
    verdict: "DENY",
    blastRadius: "$1,420.00 USD",
    prevHash: "sha256:9d11f0a2b7c3...2c09",
    bodyDigest: "sha256:0a44c2d1e890...4a77",
    ed25519Sig: "ed25519:5b88d0...6a21",
    policyDigest: "sha256:3b19e0f2c4a1...77e2",
    args: { charge: "ch_3Qx8...", amount_cents: 142000 },
    note: "Fail-closed denial: unregistered tool call classified R3.",
  },
];

export const INITIAL_HOLDS: PendingHold[] = [
  {
    id: "hld_9042",
    createdAt: "16:34:12 CET",
    expiresIn: "04m 18s",
    agent: "claude-code/local-dev",
    tool: "postgres.execute_write",
    target: "postgres://void_demo/orders",
    rClass: "R3",
    blastRadius: "2 rows",
    reason: "Target delete classified R3 (irreversible precondition) by policy/default.yaml.",
    operationDigest: "sha256:6d81b3f9a2c4...09fa",
    policyDigest: "sha256:3b19e0f2c4a1...77e2",
    scope: "db:void_demo:orders:delete",
    payload: "DELETE FROM orders WHERE id IN (17, 23);",
    status: "pending",
  },
  {
    id: "hld_9041",
    createdAt: "16:19:33 CET",
    expiresIn: "02m 45s",
    agent: "ops-agent/staging",
    tool: "s3.put_bucket_policy",
    target: "s3://nomo-artifacts",
    rClass: "R2",
    blastRadius: "Bucket ACL",
    reason: "R2 mitigable-only bucket policy change requires human approval.",
    operationDigest: "sha256:5e41d0a8c912...66b0",
    policyDigest: "sha256:3b19e0f2c4a1...77e2",
    scope: "s3:nomo-artifacts:policy",
    payload: '{ "Effect": "Allow", "Action": "s3:GetObject", "Resource": "arn:aws:s3:::nomo-artifacts/releases/*" }',
    status: "pending",
  },
];

export const POLICY_RULES: PolicyRule[] = [
  {
    id: "rule-r0-allow",
    rClass: "R0",
    match: "Any registered R0 tool",
    threshold: "Direct inverse declared",
    action: "ALLOW",
    precondition: "Ledger write succeeds before dispatch",
  },
  {
    id: "rule-r1-small",
    rClass: "R1",
    match: "postgres.execute_write / s3.put_object",
    threshold: "< 100 rows or < 5 MiB",
    action: "ALLOW",
    precondition: "Before-image captured in encrypted vault",
  },
  {
    id: "rule-r1-large",
    rClass: "R1",
    match: "postgres.execute_write",
    threshold: ">= 100 rows or unknown blast radius",
    action: "HOLD",
    precondition: "Exact operationDigest + policyDigest recheck",
  },
  {
    id: "rule-r2-hold",
    rClass: "R2",
    match: "IAM / ACL / external webhook mutations",
    threshold: "All calls",
    action: "HOLD",
    precondition: "Operator approval before expiry",
  },
  {
    id: "rule-r3-gate",
    rClass: "R3",
    match: "Irreversible deletes, financial writes, force-push",
    threshold: "All calls",
    action: "DENY",
    precondition: "Denied unless explicit override + approval hold",
  },
];

export const INITIAL_SNAPSHOTS: ReplaySnapshot[] = [
  {
    id: "snp_401",
    ledgerSeq: 146,
    capturedAt: "2026-12-30 16:28:04 CET",
    connector: "s3",
    target: "s3://nomo-artifacts/releases/v1.0.1.json",
    rClass: "R1",
    driftStatus: "clean",
    driftDetail: "Current object ETag matches post-write receipt. Safe to restore previous version.",
    consentDigest: "sha256:88a1c0e4f2b9...55d1",
    beforeSummary: '{ "version": "1.0.0", "sha256": "e3b0c442..." }',
    afterSummary: '{ "version": "1.0.1", "sha256": "7a02f1bc..." }',
    replayed: false,
  },
  {
    id: "snp_398",
    ledgerSeq: 139,
    capturedAt: "2026-12-30 15:42:17 CET",
    connector: "postgres",
    target: "postgres://void_demo/orders (12 rows)",
    rClass: "R1",
    driftStatus: "clean",
    driftDetail: "All 12 row checksums match ledger receipt. Guarded replay eligible.",
    consentDigest: "sha256:41f9d2a7e6c0...12ab",
    beforeSummary: "12 draft orders (status = 'draft', updated_at = 2026-12-30T14:10Z)",
    afterSummary: "12 rows updated (status = 'archived')",
    replayed: false,
  },
  {
    id: "snp_394",
    ledgerSeq: 131,
    capturedAt: "2026-12-30 14:55:02 CET",
    connector: "postgres",
    target: "postgres://void_demo/customers (3 rows)",
    rClass: "R1",
    driftStatus: "drifted",
    driftDetail: "Row id=88 was modified externally at 15:18 CET. Guarded replay refuses to overwrite newer writes.",
    consentDigest: "sha256:00e3a9c8b4f1...7e44",
    beforeSummary: "3 customer rows (tier = 'free')",
    afterSummary: "3 customer rows (tier = 'pro') — DRIFT DETECTED",
    replayed: false,
  },
];
