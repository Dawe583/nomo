import { useEffect, useState } from "react";
import {
  ArrowRight,
  ArrowUpRight,
  CheckCircle2,
  Cpu,
  FileCheck2,
  Github,
  History,
  KeyRound,
  Layers,
  Menu,
  Moon,
  Shield,
  ShieldCheck,
  Smartphone,
  Sun,
  TerminalSquare,
  Users,
  X,
} from "lucide-react";
import { NomoMark } from "./components/NomoMark";
import { HeroDecisionDemo } from "./components/HeroDecisionDemo";
import { InstallSection } from "./components/InstallSection";

const PILLARS = [
  {
    icon: Shield,
    title: "Fail-Closed MCP Proxy",
    tag: "WRITE-PATH GATE",
    desc: "Sits between your agent and MCP upstreams over stdio or HTTP. Unknown tools, invalid policies, and ledger errors deny by default.",
  },
  {
    icon: Layers,
    title: "R0–R3 Reversibility Policy",
    tag: "CONTEXT-AWARE",
    desc: "Reversibility belongs to a specific call under declared preconditions — not permanently to a tool. Unknown blast radius is never zero.",
  },
  {
    icon: KeyRound,
    title: "Ed25519 Hash-Chained Ledger",
    tag: "OFFLINE VERIFIABLE",
    desc: "Every allow, hold, and deny is recorded before dispatch with SHA-256 chain links and Ed25519 signatures. Verify offline with zero runtime deps.",
  },
  {
    icon: History,
    title: "Guarded Replay & Vault",
    tag: "DRIFT-REFUSING",
    desc: "Captures encrypted before-images for Postgres and S3 writes. Replay refuses state drift and requires complete captured state to reverse.",
  },
];

const PIPELINE = [
  {
    step: "01",
    title: "Classify & Decide",
    accent: "text-brand-coral",
    desc: "The reversibility registry evaluates tool, arguments, and target facts against policy/default.yaml to emit Allow, Hold, or Deny.",
    meta: "R0 · R1 · R2 · R3 + blast-radius thresholds",
  },
  {
    step: "02",
    title: "Sign & Record",
    accent: "text-brand-teal",
    desc: "Before forwarding any call, NOMO appends a SHA-256 linked, Ed25519-signed entry to the append-only ledger. Holds recheck exact digests on release.",
    meta: "operationDigest + policyDigest + Ed25519 sig",
  },
  {
    step: "03",
    title: "Dispatch or Replay",
    accent: "text-primary",
    desc: "Approved writes execute with before-image capture. If something goes wrong, guarded replay verifies preconditions and refuses drift.",
    meta: "Postgres & S3 vault · offline verifier",
  },
];

const R_CLASSES = [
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
];

const AUDIENCE = [
  {
    icon: Cpu,
    role: "AI Agent & Platform Engineers",
    desc: "Give coding and ops agents real MCP write tools without crossing your fingers. Gate every database, cloud, and repo mutation deterministically.",
  },
  {
    icon: ShieldCheck,
    role: "Security & Compliance Reviewers",
    desc: "Receive an exported JSONL ledger bundle and a trusted public key, then verify sequence continuity, body digests, and Ed25519 signatures offline.",
  },
  {
    icon: Users,
    role: "Solo Builders & Local-Model Operators",
    desc: "Review local model edits hunk-by-hunk in the Rust TUI with an isolated project copy — no container required, no silent writes.",
  },
];

const SURFACES = [
  {
    icon: TerminalSquare,
    title: "Rust TUI",
    badge: "Default frontend",
    cmd: "pnpm tui:rs && pnpm tui",
    desc: "Native binary in packages/tui-rs over NDJSON stdio. 8 themes, slash autocomplete, hunk diff review, and instant a/d approval holds.",
  },
  {
    icon: FileCheck2,
    title: "Web Control Plane",
    badge: "Loopback GUI",
    cmd: "pnpm gui",
    desc: "Inspect hash-chained ledgers, resolve held approvals with exact consent digests, manage guarded replay, and configure postures.",
  },
  {
    icon: Smartphone,
    title: "Swift Companion",
    badge: "iOS & macOS",
    cmd: "pnpm apple:project",
    desc: "Native Apple companion app (apps/apple) sharing NOMO's canonical WCAG 2.1 AA design token contract across platforms.",
  },
];

export default function App() {
  const [dark, setDark] = useState(true);
  const [mobileMenu, setMobileMenu] = useState(false);
  const [email, setEmail] = useState("");
  const [role, setRole] = useState("engineering");
  const [submitted, setSubmitted] = useState(false);
  const [emailError, setEmailError] = useState("");

  useEffect(() => {
    document.documentElement.classList.toggle("dark", dark);
  }, [dark]);

  const handleWaitlist = (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = email.trim();
    if (!trimmed || !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(trimmed)) {
      setEmailError("Please enter a valid work or personal email address.");
      return;
    }
    setEmailError("");
    setSubmitted(true);
  };

  return (
    <div className="min-h-screen bg-background text-foreground">
      {/* Skip link for keyboard accessibility */}
      <a
        href="#main"
        className="sr-only focus:not-sr-only focus:fixed focus:top-3 focus:left-3 focus:z-50 focus:rounded-md focus:bg-primary focus:px-3 focus:py-2 focus:text-sm focus:text-primary-foreground"
      >
        Skip to content
      </a>

      {/* Header */}
      <header className="sticky top-0 z-40 border-b border-border/80 bg-background/85 backdrop-blur-md">
        <div className="mx-auto flex h-16 max-w-6xl items-center justify-between px-4 sm:px-6">
          <a href="#" className="flex items-center gap-2.5 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring rounded-md">
            <NomoMark className="size-7" />
            <span className="font-mono text-sm font-semibold tracking-wider">NOMO</span>
            <span className="hidden sm:inline-block rounded border border-border bg-secondary px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground">
              v1.0.1 beta
            </span>
          </a>

          <nav aria-label="Primary" className="hidden md:flex items-center gap-6 text-sm text-muted-foreground">
            <a href="#what" className="hover:text-foreground transition-colors">Architecture</a>
            <a href="#how" className="hover:text-foreground transition-colors">Policy &amp; Ledger</a>
            <a href="#surfaces" className="hover:text-foreground transition-colors">Surfaces</a>
            <a href="#install" className="hover:text-foreground transition-colors">Install</a>
            <a href="#waitlist" className="hover:text-foreground transition-colors">Early Access</a>
          </nav>

          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={() => setDark((d) => !d)}
              aria-label={dark ? "Switch to light mode" : "Switch to dark mode"}
              className="inline-flex size-9 items-center justify-center rounded-md border border-border bg-background text-foreground hover:bg-accent transition-colors cursor-pointer"
            >
              {dark ? <Sun className="size-4" /> : <Moon className="size-4" />}
            </button>
            <a
              href="https://github.com/Dawe583/nomo"
              target="_blank"
              rel="noreferrer"
              className="hidden sm:inline-flex items-center gap-1.5 rounded-md border border-border bg-background px-3 py-1.5 text-xs font-medium text-foreground hover:bg-accent transition-colors"
            >
              <Github className="size-3.5" />
              GitHub
            </a>
            <a
              href="#install"
              className="hidden sm:inline-flex items-center gap-1.5 rounded-md bg-primary px-3.5 py-1.5 text-xs font-medium text-primary-foreground hover:bg-primary/90 transition-colors"
            >
              Quick start
              <ArrowRight className="size-3.5" />
            </a>
            <button
              type="button"
              onClick={() => setMobileMenu((m) => !m)}
              aria-label="Toggle menu"
              className="inline-flex md:hidden size-9 items-center justify-center rounded-md border border-border bg-background text-foreground cursor-pointer"
            >
              {mobileMenu ? <X className="size-4" /> : <Menu className="size-4" />}
            </button>
          </div>
        </div>

        {mobileMenu && (
          <div className="border-t border-border bg-background px-4 py-4 md:hidden">
            <div className="flex flex-col gap-3 text-sm">
              <a href="#what" onClick={() => setMobileMenu(false)} className="py-1 text-muted-foreground hover:text-foreground">Architecture</a>
              <a href="#how" onClick={() => setMobileMenu(false)} className="py-1 text-muted-foreground hover:text-foreground">Policy &amp; Ledger</a>
              <a href="#surfaces" onClick={() => setMobileMenu(false)} className="py-1 text-muted-foreground hover:text-foreground">Surfaces</a>
              <a href="#install" onClick={() => setMobileMenu(false)} className="py-1 text-muted-foreground hover:text-foreground">Install</a>
              <a href="#waitlist" onClick={() => setMobileMenu(false)} className="py-1 text-muted-foreground hover:text-foreground">Early Access</a>
              <a
                href="https://github.com/Dawe583/nomo"
                target="_blank"
                rel="noreferrer"
                className="inline-flex items-center gap-2 pt-2 font-medium text-primary"
              >
                <Github className="size-4" />
                Dawe583/nomo on GitHub
              </a>
            </div>
          </div>
        )}
      </header>

      <main id="main">
        {/* Hero */}
        <section className="relative overflow-hidden py-16 sm:py-24">
          <div className="mx-auto max-w-6xl px-4 sm:px-6">
            <div className="grid gap-12 lg:grid-cols-12 lg:items-center">
              <div className="flex flex-col gap-6 lg:col-span-6">
                <div className="inline-flex w-fit items-center gap-2 rounded-full border border-border bg-secondary px-3 py-1 text-xs font-mono text-muted-foreground">
                  <span className="size-2 rounded-full bg-good" />
                  <span>Fail-closed MCP write-path gate · Apache-2.0</span>
                </div>

                <h1 className="font-serif text-5xl sm:text-6xl lg:text-[4.25rem] leading-[1.03] tracking-tight text-foreground">
                  Who approves the next{" "}
                  <span className="italic text-brand-coral">AI write</span>?
                </h1>

                <p className="text-base sm:text-lg text-muted-foreground leading-relaxed max-w-xl">
                  NOMO checks MCP tool calls before they reach your databases, repos, and cloud targets.
                  Enforce <span className="font-mono text-foreground">R0–R3</span> reversibility policies, pause risky writes for exact-digest approval, and verify the Ed25519 hash-chained ledger offline.
                </p>

                <div className="flex flex-wrap items-center gap-3 pt-1">
                  <a
                    href="#install"
                    className="inline-flex items-center gap-2 rounded-md bg-primary px-5 py-2.5 text-sm font-medium text-primary-foreground hover:bg-primary/90 transition-colors"
                  >
                    Run local simulation
                    <ArrowRight className="size-4" />
                  </a>
                  <a
                    href="https://github.com/Dawe583/nomo"
                    target="_blank"
                    rel="noreferrer"
                    className="inline-flex items-center gap-2 rounded-md border border-border bg-card px-5 py-2.5 text-sm font-medium text-foreground hover:bg-accent transition-colors"
                  >
                    <Github className="size-4" />
                    Read source &amp; docs
                  </a>
                </div>

                <div className="flex flex-wrap items-center gap-x-5 gap-y-2 pt-2 text-xs font-mono text-muted-foreground">
                  <span>• Ed25519 + SHA-256 ledger</span>
                  <span>• Zero-dep offline verifier</span>
                  <span>• Rust TUI + Web + Swift</span>
                </div>
              </div>

              <div className="lg:col-span-6 flex flex-col gap-4">
                <HeroDecisionDemo />

                {/* Studio Asset Placeholder */}
                <div className="rounded-xl border border-dashed border-brand-teal/50 bg-secondary/40 p-4">
                  <div className="flex items-center justify-between gap-2 text-xs font-mono">
                    <span className="text-brand-teal font-semibold">
                      [STUDIO ASSET SLOT · HERO VISUAL]
                    </span>
                    <span className="text-muted-foreground">16:9 · MP4 / WebM / Poster</span>
                  </div>
                  <p className="mt-1.5 text-xs text-muted-foreground">
                    Reserved for Studio&apos;s 3D hero teaser / live MCP write-path motion loop (dark + light poster frames).
                  </p>
                </div>
              </div>
            </div>
          </div>
        </section>

        {/* What NOMO is */}
        <section id="what" className="border-t border-border py-20 sm:py-24">
          <div className="mx-auto max-w-6xl px-4 sm:px-6">
            <div className="flex flex-col gap-3 max-w-2xl">
              <span className="font-mono text-xs uppercase tracking-widest text-brand-coral">
                What NOMO is
              </span>
              <h2 className="font-serif text-3xl sm:text-5xl tracking-tight text-foreground">
                Accountable write governance for autonomous agents
              </h2>
              <p className="text-sm sm:text-base text-muted-foreground leading-relaxed">
                Prompt instructions are advisory. NOMO enforces a cryptographic, fail-closed boundary on the actual MCP wire before a single destructive mutation runs.
              </p>
            </div>

            <div className="mt-12 grid gap-5 sm:grid-cols-2">
              {PILLARS.map((p) => {
                const Icon = p.icon;
                return (
                  <div
                    key={p.title}
                    className="flex flex-col gap-3 rounded-xl border border-border bg-card p-6"
                  >
                    <div className="flex items-center justify-between">
                      <div className="flex size-10 items-center justify-center rounded-lg border border-border bg-secondary text-foreground">
                        <Icon className="size-5" />
                      </div>
                      <span className="font-mono text-[11px] tracking-wider text-muted-foreground">
                        {p.tag}
                      </span>
                    </div>
                    <h3 className="text-lg font-semibold text-foreground">{p.title}</h3>
                    <p className="text-sm text-muted-foreground leading-relaxed">{p.desc}</p>
                  </div>
                );
              })}
            </div>
          </div>
        </section>

        {/* How it works: Policy -> Ledger -> Replay */}
        <section id="how" className="border-t border-border bg-secondary/30 py-20 sm:py-24">
          <div className="mx-auto max-w-6xl px-4 sm:px-6">
            <div className="flex flex-col gap-3 max-w-2xl">
              <span className="font-mono text-xs uppercase tracking-widest text-brand-teal">
                How it works
              </span>
              <h2 className="font-serif text-3xl sm:text-5xl tracking-tight text-foreground">
                Policy → Ledger → Guarded Replay
              </h2>
              <p className="text-sm sm:text-base text-muted-foreground leading-relaxed">
                Every MCP tool call traverses a deterministic three-stage governance spine before touching production state.
              </p>
            </div>

            <div className="mt-12 grid gap-5 lg:grid-cols-3">
              {PIPELINE.map((item) => (
                <div
                  key={item.step}
                  className="flex flex-col justify-between gap-4 rounded-xl border border-border bg-card p-6"
                >
                  <div className="flex flex-col gap-3">
                    <span className={`font-mono text-xs font-semibold ${item.accent}`}>
                      STAGE {item.step}
                    </span>
                    <h3 className="text-xl font-semibold text-foreground">{item.title}</h3>
                    <p className="text-sm text-muted-foreground leading-relaxed">{item.desc}</p>
                  </div>
                  <div className="rounded-md border border-border bg-background px-3 py-2 font-mono text-[11px] text-muted-foreground">
                    {item.meta}
                  </div>
                </div>
              ))}
            </div>

            {/* R0-R3 table + Operating postures */}
            <div className="mt-12 grid gap-6 lg:grid-cols-12">
              <div className="lg:col-span-8 rounded-xl border border-border bg-card overflow-hidden">
                <div className="border-b border-border bg-secondary/50 px-5 py-3.5">
                  <h3 className="text-sm font-semibold text-foreground">
                    What can you undo? — R0–R3 Reversibility Classes
                  </h3>
                </div>
                <div className="divide-y divide-border">
                  {R_CLASSES.map((r) => (
                    <div key={r.code} className="grid gap-2 p-4 sm:grid-cols-12 sm:items-center">
                      <div className="sm:col-span-3 flex items-center gap-2">
                        <span className={`rounded border px-2 py-0.5 font-mono text-xs font-semibold ${r.tone}`}>
                          {r.code}
                        </span>
                        <span className="text-xs font-medium text-foreground">{r.label}</span>
                      </div>
                      <p className="sm:col-span-5 text-xs text-muted-foreground">{r.meaning}</p>
                      <p className="sm:col-span-4 font-mono text-xs text-foreground sm:text-right">
                        {r.posture}
                      </p>
                    </div>
                  ))}
                </div>
              </div>

              <div className="lg:col-span-4 flex flex-col gap-4 rounded-xl border border-border bg-card p-5">
                <h3 className="text-sm font-semibold text-foreground">Operating Postures</h3>
                <div className="flex flex-col gap-3">
                  <div className="rounded-lg border border-good/35 bg-good/10 p-3.5">
                    <div className="flex items-center justify-between">
                      <span className="font-mono text-xs font-semibold text-good">fail-closed</span>
                      <span className="font-mono text-[10px] uppercase text-muted-foreground">Default</span>
                    </div>
                    <p className="mt-1.5 text-xs text-muted-foreground leading-relaxed">
                      Unknown tools, unclassified calls, invalid policy, ledger failures, and internal errors deny. Availability is traded for safety.
                    </p>
                  </div>
                  <div className="rounded-lg border border-border bg-secondary/50 p-3.5">
                    <div className="flex items-center justify-between">
                      <span className="font-mono text-xs font-semibold text-foreground">observe</span>
                      <span className="font-mono text-[10px] uppercase text-muted-foreground">Shadow only</span>
                    </div>
                    <p className="mt-1.5 text-xs text-muted-foreground leading-relaxed">
                      Forwards calls and records decisions where possible. Non-allow verdicts print to stderr. Use only for trials and shadow runs.
                    </p>
                  </div>
                </div>
              </div>
            </div>
          </div>
        </section>

        {/* Who it's for */}
        <section className="border-t border-border py-20 sm:py-24">
          <div className="mx-auto max-w-6xl px-4 sm:px-6">
            <div className="flex flex-col gap-3 max-w-2xl">
              <span className="font-mono text-xs uppercase tracking-widest text-brand-coral">
                Who it&apos;s for
              </span>
              <h2 className="font-serif text-3xl sm:text-5xl tracking-tight text-foreground">
                Built for teams that can&apos;t afford silent agent mistakes
              </h2>
            </div>

            <div className="mt-12 grid gap-5 md:grid-cols-3">
              {AUDIENCE.map((a) => {
                const Icon = a.icon;
                return (
                  <div key={a.role} className="flex flex-col gap-3 rounded-xl border border-border bg-card p-6">
                    <Icon className="size-5 text-brand-teal" />
                    <h3 className="text-base font-semibold text-foreground">{a.role}</h3>
                    <p className="text-sm text-muted-foreground leading-relaxed">{a.desc}</p>
                  </div>
                );
              })}
            </div>
          </div>
        </section>

        {/* Operator Surfaces */}
        <section id="surfaces" className="border-t border-border bg-secondary/30 py-20 sm:py-24">
          <div className="mx-auto max-w-6xl px-4 sm:px-6">
            <div className="flex flex-col gap-3 max-w-2xl">
              <span className="font-mono text-xs uppercase tracking-widest text-brand-teal">
                Operator Surfaces
              </span>
              <h2 className="font-serif text-3xl sm:text-5xl tracking-tight text-foreground">
                Terminal, Web Control Plane &amp; Native Swift
              </h2>
              <p className="text-sm sm:text-base text-muted-foreground leading-relaxed">
                One open governance spine, three focused operator interfaces sharing the same cryptographic approval model.
              </p>
            </div>

            <div className="mt-12 grid gap-5 md:grid-cols-3">
              {SURFACES.map((s) => {
                const Icon = s.icon;
                return (
                  <div key={s.title} className="flex flex-col justify-between gap-4 rounded-xl border border-border bg-card p-6">
                    <div className="flex flex-col gap-3">
                      <div className="flex items-center justify-between">
                        <Icon className="size-5 text-foreground" />
                        <span className="rounded border border-border bg-secondary px-2 py-0.5 font-mono text-[11px] text-muted-foreground">
                          {s.badge}
                        </span>
                      </div>
                      <h3 className="text-lg font-semibold text-foreground">{s.title}</h3>
                      <p className="text-sm text-muted-foreground leading-relaxed">{s.desc}</p>
                    </div>
                    <code className="rounded-md border border-border bg-background px-3 py-2 font-mono text-xs text-foreground">
                      {s.cmd}
                    </code>
                  </div>
                );
              })}
            </div>

            {/* Studio Asset Placeholder for Product Showcase */}
            <div className="mt-8 rounded-xl border border-dashed border-brand-coral/50 bg-card/60 p-6 text-center">
              <p className="font-mono text-xs font-semibold text-brand-coral">
                [STUDIO ASSET SLOT · OPERATOR SURFACES SHOWCASE]
              </p>
              <p className="mt-1.5 text-xs text-muted-foreground max-w-xl mx-auto">
                Reserved for Studio&apos;s annotated screenshots / walkthrough clips of the Rust TUI approval hold, Web Control Plane ledger inspector, and iOS Swift Companion.
              </p>
            </div>
          </div>
        </section>

        {/* Install Section */}
        <InstallSection />

        {/* Waitlist / Early Access CTA */}
        <section id="waitlist" className="border-t border-border bg-secondary/30 py-20 sm:py-24">
          <div className="mx-auto max-w-3xl px-4 sm:px-6 text-center">
            <span className="font-mono text-xs uppercase tracking-widest text-brand-coral">
              Early Access &amp; Updates
            </span>
            <h2 className="mt-3 font-serif text-3xl sm:text-5xl tracking-tight text-foreground">
              Follow the Fleet Control Plane roadmap
            </h2>
            <p className="mt-4 text-sm sm:text-base text-muted-foreground leading-relaxed">
              The open governance spine is Apache-2.0 today. Join the waitlist for hosted Fleet Identity, managed recovery vaults, and release notes from David Sak.
            </p>

            {submitted ? (
              <div className="mt-8 inline-flex items-center gap-2.5 rounded-xl border border-good/40 bg-good/10 px-5 py-4 text-sm text-good">
                <CheckCircle2 className="size-5 shrink-0" />
                <span>
                  Recorded locally for preview (<span className="font-mono">{email}</span>). Backend waitlist endpoint will be wired by Forge.
                </span>
              </div>
            ) : (
              <form
                onSubmit={handleWaitlist}
                noValidate
                className="mt-8 flex flex-col gap-3 rounded-xl border border-border bg-card p-5 text-left sm:p-6"
              >
                <div className="grid gap-3 sm:grid-cols-12">
                  <div className="sm:col-span-7 flex flex-col gap-1.5">
                    <label htmlFor="waitlist-email" className="text-xs font-medium text-foreground">
                      Email address
                    </label>
                    <input
                      id="waitlist-email"
                      type="email"
                      required
                      value={email}
                      onChange={(e) => setEmail(e.target.value)}
                      placeholder="you@company.com"
                      aria-invalid={Boolean(emailError)}
                      className="h-10 rounded-md border border-input bg-background px-3 text-sm text-foreground placeholder:text-muted-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                    />
                  </div>
                  <div className="sm:col-span-5 flex flex-col gap-1.5">
                    <label htmlFor="waitlist-role" className="text-xs font-medium text-foreground">
                      Primary focus
                    </label>
                    <select
                      id="waitlist-role"
                      value={role}
                      onChange={(e) => setRole(e.target.value)}
                      className="h-10 rounded-md border border-input bg-background px-3 text-sm text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                    >
                      <option value="engineering">AI / Platform Engineering</option>
                      <option value="security">Security &amp; Audit</option>
                      <option value="solo">Solo / Local Coding Agents</option>
                    </select>
                  </div>
                </div>
                {emailError && (
                  <p role="alert" className="text-xs text-destructive">
                    {emailError}
                  </p>
                )}
                <div className="flex flex-wrap items-center justify-between gap-3 pt-1">
                  <span className="text-xs text-muted-foreground">
                    Form UI preview only — no third-party tracker or paid backend.
                  </span>
                  <button
                    type="submit"
                    className="inline-flex items-center gap-2 rounded-md bg-primary px-5 py-2 text-sm font-medium text-primary-foreground hover:bg-primary/90 transition-colors cursor-pointer"
                  >
                    Join waitlist
                    <ArrowRight className="size-4" />
                  </button>
                </div>
              </form>
            )}
          </div>
        </section>
      </main>

      {/* Footer */}
      <footer className="border-t border-border py-12">
        <div className="mx-auto flex max-w-6xl flex-col gap-8 px-4 sm:px-6 md:flex-row md:items-center md:justify-between">
          <div className="flex flex-col gap-2">
            <div className="flex items-center gap-2.5">
              <NomoMark className="size-6" />
              <span className="font-mono text-sm font-semibold tracking-wider">NOMO</span>
            </div>
            <p className="text-xs text-muted-foreground max-w-sm">
              Built by David Sak (<a href="https://x.com/Dejvyq" target="_blank" rel="noreferrer" className="underline underline-offset-4 hover:text-foreground">@Dejvyq</a> · <a href="https://dsak.tech" target="_blank" rel="noreferrer" className="underline underline-offset-4 hover:text-foreground">dsak.tech</a>). Open governance spine licensed under Apache-2.0.
            </p>
          </div>

          <div className="flex flex-wrap items-center gap-5 text-xs text-muted-foreground">
            <a href="https://github.com/Dawe583/nomo" target="_blank" rel="noreferrer" className="inline-flex items-center gap-1 hover:text-foreground">
              GitHub <ArrowUpRight className="size-3" />
            </a>
            <a href="https://github.com/Dawe583/nomo/blob/main/docs/HANDBOOK.md" target="_blank" rel="noreferrer" className="inline-flex items-center gap-1 hover:text-foreground">
              Handbook <ArrowUpRight className="size-3" />
            </a>
            <a href="https://github.com/Dawe583/nomo/blob/main/docs/HANDBOOK.cs.md" target="_blank" rel="noreferrer" className="inline-flex items-center gap-1 hover:text-foreground">
              Česky <ArrowUpRight className="size-3" />
            </a>
            <a href="https://github.com/Dawe583/nomo/blob/main/SECURITY.md" target="_blank" rel="noreferrer" className="inline-flex items-center gap-1 hover:text-foreground">
              Security <ArrowUpRight className="size-3" />
            </a>
            <a href="https://github.com/Dawe583/nomo/blob/main/LICENSE" target="_blank" rel="noreferrer" className="inline-flex items-center gap-1 hover:text-foreground">
              Apache-2.0 <ArrowUpRight className="size-3" />
            </a>
          </div>
        </div>
      </footer>
    </div>
  );
}
