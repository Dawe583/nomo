/**
 * Centralized landing page copy for NOMO.
 * Structured so copy and SEO updates (Beacon) can be made in one file
 * without touching layout or component code.
 *
 * Style note (docs/STANDARDS.md section 1): avoid em dashes and en dashes.
 */

export const SITE_LINKS = {
  github: "https://github.com/Dawe583/nomo",
  handbookEn: "https://github.com/Dawe583/nomo/blob/main/docs/HANDBOOK.md",
  handbookCs: "https://github.com/Dawe583/nomo/blob/main/docs/HANDBOOK.cs.md",
  whitepaper: "/whitepaper/",
  security: "https://github.com/Dawe583/nomo/blob/main/SECURITY.md",
  license: "https://github.com/Dawe583/nomo/blob/main/LICENSE",
  founderX: "https://x.com/Dejvyq",
  founderSite: "https://dsak.tech",
} as const;

export const HERO_COPY = {
  eyebrow: "Fail-closed MCP write-path gate · Apache-2.0 open spine",
  headlineLead: "Decide which ",
  headlineAccent: "AI writes",
  headlineTail: " go through.",
  subheadline:
    "NOMO checks MCP tool calls before they reach your systems. Set an R0 to R3 reversibility policy, pause risky writes for human approval, verify the Ed25519 hash-chained ledger offline, and undo supported captured changes.",
  primaryCta: "Try the local simulation",
  secondaryCta: "Open GitHub repo",
  highlights: [
    "Ed25519 + SHA-256 ledger",
    "Zero-dep offline verifier",
    "Rust TUI, Web UI, read-only iOS companion",
  ],
} as const;

export const PILLARS_COPY = {
  eyebrow: "What NOMO is",
  title: "Pre-write governance for MCP tool calls",
  subtitle:
    "Prompt instructions are advisory and NOMO is not a sandbox. For calls routed through the proxy, NOMO enforces a fail-closed policy gate and records every decision before dispatch.",
  items: [
    {
      id: "proxy",
      title: "Fail-Closed MCP Proxy",
      tag: "WRITE-PATH GATE",
      desc: "Sits between your agent and MCP upstreams over stdio or HTTP. Unknown tools, invalid policies, and ledger errors deny by default.",
    },
    {
      id: "policy",
      title: "R0 to R3 Reversibility Policy",
      tag: "CONTEXT-AWARE",
      desc: "Reversibility belongs to a specific call under declared preconditions, not permanently to a tool. Unknown blast radius is never treated as zero.",
    },
    {
      id: "ledger",
      title: "Ed25519 Hash-Chained Ledger",
      tag: "OFFLINE VERIFIABLE",
      desc: "Every allow, hold, and deny is written before dispatch with SHA-256 chain links and Ed25519 signatures. Reviewers verify bundles offline with zero runtime dependencies.",
    },
    {
      id: "replay",
      title: "Guarded Replay & Before-Images",
      tag: "DRIFT-REFUSING",
      desc: "Captures encrypted before-images for supported Postgres, S3, and document writes. Guarded replay refuses to proceed when live state has drifted.",
    },
  ],
} as const;

export const PIPELINE_COPY = {
  eyebrow: "How it works",
  title: "Policy -> Ledger -> Guarded Replay",
  subtitle:
    "Every MCP tool call routed through NOMO passes through three explicit stages before touching a target system.",
  stages: [
    {
      step: "01",
      title: "Classify & Decide",
      accent: "text-brand-coral",
      desc: "The reversibility registry evaluates the tool, arguments, and target facts against policy/default.yaml to emit Allow, Hold, or Deny.",
      meta: "R0, R1, R2, R3 + blast-radius thresholds",
    },
    {
      step: "02",
      title: "Sign & Record",
      accent: "text-brand-teal",
      desc: "Before forwarding a call, NOMO appends a SHA-256 linked, Ed25519-signed entry to the append-only ledger. Held calls recheck exact digests on release.",
      meta: "operationDigest + policyDigest + Ed25519 sig",
    },
    {
      step: "03",
      title: "Dispatch or Replay",
      accent: "text-primary",
      desc: "Approved writes execute with before-image capture where supported. If a supported write needs reversal, guarded replay verifies preconditions and refuses drift.",
      meta: "Postgres & S3 vault · offline verifier",
    },
  ],
} as const;

export const R_CLASSES_COPY = [
  {
    code: "R0",
    label: "Fully reversible",
    meaning: "Direct inverse exists under declared preconditions.",
    posture: "Allow with signed ledger",
    tone: "border-good/40 bg-good/15 text-good",
  },
  {
    code: "R1",
    label: "Reversible with trace",
    meaning: "Recoverable via captured before-image or transaction trace.",
    posture: "Allow small blast radius; hold large",
    tone: "border-brand-teal/40 bg-brand-teal/15 text-brand-teal",
  },
  {
    code: "R2",
    label: "Mitigable only",
    meaning: "Cannot be cleanly undone; only compensating actions exist.",
    posture: "Hold for review or deny",
    tone: "border-warning/40 bg-warning/15 text-warning",
  },
  {
    code: "R3",
    label: "Irreversible",
    meaning: "Destructive or external side effect with no rollback path.",
    posture: "Hold with exact digest or deny",
    tone: "border-destructive/40 bg-destructive/15 text-destructive",
  },
] as const;

export const COMPARISON_COPY = {
  eyebrow: "Comparison",
  title: "Why a write-path gate instead of prompts or full rollbacks",
  subtitle:
    "A factual look at what prompt rules, full database restores, and NOMO each cover.",
  rows: [
    {
      dimension: "Enforcement point",
      prompts: "Advisory text inside the model context.",
      fullRestore: "After the damage has already happened.",
      nomo: "Before dispatch on the MCP proxy wire (fail-closed).",
    },
    {
      dimension: "Approval integrity",
      prompts: "No cryptographic check on final arguments.",
      fullRestore: "Not applicable.",
      nomo: "Exact operationDigest and policyDigest rechecked on release.",
    },
    {
      dimension: "Audit trail",
      prompts: "Unverified chat logs.",
      fullRestore: "Backup timestamps only.",
      nomo: "SHA-256 hash-chained, Ed25519-signed JSONL ledger verifiable offline.",
    },
    {
      dimension: "Recovery precision",
      prompts: "None.",
      fullRestore: "Rewinds whole tables and can erase unrelated writes.",
      nomo: "Targeted before-image restore for supported R1 writes; refuses drift.",
    },
  ],
  whitepaperNote: "Read the architecture and roadmap in the Agent Identity & Fleet Control Plane whitepaper.",
} as const;

export const AUDIENCE_COPY = {
  eyebrow: "Who it's for",
  title: "Built for developers and operators giving agents write access",
  items: [
    {
      id: "engineers",
      role: "Developers & Platform Teams",
      desc: "Route agent MCP write calls through an explicit policy boundary with human approval holds and verifiable receipts, without rewriting upstream tools.",
    },
    {
      id: "security",
      role: "Security & Audit Reviewers",
      desc: "Take an exported JSONL ledger bundle and an independently obtained public key, then verify sequence continuity, body digests, and Ed25519 signatures offline.",
    },
    {
      id: "solo",
      role: "Local-Model & Terminal Operators",
      desc: "Review local model edits hunk-by-hunk in the Rust TUI against an isolated project copy before approving any file write.",
    },
  ],
} as const;

export const SURFACES_COPY = {
  eyebrow: "Operator Surfaces",
  title: "Rust TUI, Local Web UI, and Read-Only iOS Companion",
  subtitle:
    "Desktop app builds (apps/desktop) were removed in December 2026 and are not published. The CLI/TUI, loopback web UI, and read-only Swift companion are the supported surfaces.",
  items: [
    {
      id: "tui",
      title: "Rust TUI",
      badge: "Default frontend",
      cmd: "pnpm tui:rs && pnpm tui",
      desc: "Native binary in packages/tui-rs over NDJSON stdio. Includes 8 themes, slash autocomplete, hunk diff review, and a/d approval holds.",
    },
    {
      id: "web",
      title: "Local Web Control Plane",
      badge: "Loopback GUI",
      cmd: "pnpm gui",
      desc: "Inspect hash-chained ledgers, resolve held approvals with exact consent digests, review guarded replay snapshots, and manage postures.",
    },
    {
      id: "apple",
      title: "Swift Companion (iOS / macOS)",
      badge: "Read-only companion",
      cmd: "pnpm apple:project",
      desc: "Native read-only companion in apps/apple sharing NOMO's canonical WCAG 2.1 AA design token contract. Built on macOS with XcodeGen.",
    },
  ],
} as const;

export const FAQ_COPY = {
  eyebrow: "FAQ & Honest Limits",
  title: "Scope, license boundaries, and limits",
  items: [
    {
      q: "Is NOMO a sandbox or container isolation layer?",
      a: "No. NOMO is a fail-closed MCP write-path proxy and audit spine. It governs calls routed through it, but it does not sandbox OS processes or block tools invoked outside the proxy.",
    },
    {
      q: "Can NOMO undo every agent action?",
      a: "No. Reversibility depends on the call and its preconditions. R0 and supported R1 calls (such as captured Postgres, S3, and managed document changes) can be reversed when live state has not drifted. R2 and R3 calls may have no inverse, which is why NOMO pauses or denies them first.",
    },
    {
      q: "What is open source and what is paid?",
      a: "The governance spine (registry, ledger, proxy, policy engine, CLI, connectors, and zero-dependency offline verifier) is Apache-2.0. apps/control-plane and cloud are closed and paid. A feature never moves from open to paid (docs/DECISIONS.md).",
    },
    {
      q: "What is shipped today vs on the roadmap?",
      a: "Shipped in local beta from source: the MCP proxy, approval queue, Ed25519 hash-chained ledger, guarded replay, Rust TUI, loopback web UI, and offline verifier. Planned, not yet shipped: fleet-wide identity, durable revocation, inbound HTTP MCP endpoint, and standard MCP OAuth.",
    },
  ],
} as const;

export const CLOSING_CTA_COPY = {
  eyebrow: "Get Started",
  title: "Run the local simulation or inspect the source",
  subtitle:
    "No account, no newsletter gate, and no cloud dependency. Clone the Apache-2.0 repository and run the scripted Postgres hold simulation.",
  primaryLabel: "Jump to install commands",
  secondaryLabel: "Browse Dawe583/nomo on GitHub",
} as const;

export const LEARNING_COPY = {
  eyebrow: "Learning",
  title: "Learns only what you approve.",
  subtitle:
    "Correct NOMO with something like 'from now on...', and it drafts a short lesson. You read the exact text and approve it with /harness approve. Approved lessons carry into new conversations, and /harness progress shows corrections and refused calls before and after. You can also give it up to three style instructions to compare; it suggests the one you correct least, and you decide. Lessons and scores are stored on your machine. No model weights are trained.",
  commands: [
    "/harness list",
    "/harness approve 1",
    "/harness progress",
    "/harness style add Answer in one line.",
    "/harness style start",
    "/harness style use",
  ],
} as const;
