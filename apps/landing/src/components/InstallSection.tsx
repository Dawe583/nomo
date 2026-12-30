import { useState } from "react";
import { Check, Copy, Terminal } from "lucide-react";
import { cn } from "@/lib/utils";

interface InstallTab {
  id: string;
  label: string;
  note: string;
  command: string;
}

// Strictly real commands from Dawe583/nomo README.md.
const INSTALL_TABS: InstallTab[] = [
  {
    id: "sim",
    label: "Quick simulation",
    note: "Run the scripted Postgres delete simulation locally with no database connection required. Prerequisites: Node.js 24+, pnpm 10, and Git.",
    command: `git clone --depth 1 https://github.com/Dawe583/nomo.git
cd nomo
pnpm install --frozen-lockfile
node scripts/src/moment.mjs`,
  },
  {
    id: "cli",
    label: "Install CLI",
    note: "Installs into ~/.local/share/nomo-cli, builds the default Rust TUI when Cargo is available, and writes a launcher at ~/.local/bin/nomo.",
    command: `git clone --depth 1 https://github.com/Dawe583/nomo.git "$HOME/.local/share/nomo-cli"
bash "$HOME/.local/share/nomo-cli/scripts/install-nomo.sh"

# Or link globally from your checkout:
pnpm link --global
nomo`,
  },
  {
    id: "surfaces",
    label: "Rust TUI & Web UI",
    note: "Run the native Rust terminal workspace (requires Cargo/Rust), the TypeScript TUI fallback, or the local Control Plane GUI.",
    command: `# Native Rust TUI (requires Rust / Cargo)
pnpm tui:rs && pnpm tui

# TypeScript TUI fallback
pnpm tui --frontend ts

# Local Control Plane web UI
pnpm gui`,
  },
  {
    id: "verify",
    label: "Offline verifier",
    note: "Zero-dependency standalone verifier checks body digests, SHA-256 hash links, and Ed25519 signatures without loading the NOMO runtime.",
    command: `node packages/verifier/verify-ledger.mjs ledger-bundle.jsonl --public-key "$PUBLIC_KEY_SPKI"`,
  },
  {
    id: "apple",
    label: "Swift companion",
    note: "macOS only, requires XcodeGen (brew install xcodegen). Builds the read-only Apple companion from apps/apple/project.yml.",
    command: `pnpm apple:project
pnpm apple:project:check`,
  },
];

export function InstallSection() {
  const [tabId, setTabId] = useState("sim");
  const [copied, setCopied] = useState(false);

  const active = INSTALL_TABS.find((t) => t.id === tabId) ?? INSTALL_TABS[0];

  const handleCopy = async () => {
    try {
      await navigator.clipboard.writeText(active.command);
      setCopied(true);
      setTimeout(() => setCopied(false), 1800);
    } catch {
      setCopied(false);
    }
  };

  return (
    <section id="install" className="border-t border-border py-20 sm:py-24">
      <div className="mx-auto max-w-6xl px-4 sm:px-6">
        <div className="flex flex-col gap-3 max-w-2xl">
          <span className="font-mono text-xs uppercase tracking-widest text-brand-teal">
            Install &amp; Quick Start
          </span>
          <h2 className="font-serif text-3xl sm:text-5xl tracking-tight text-foreground">
            Run from source in under a minute
          </h2>
          <p className="text-sm sm:text-base text-muted-foreground leading-relaxed">
            Local beta available directly from the public Apache-2.0 repository. Prerequisites: Node.js 24+, pnpm 10, Git (plus Rust/Cargo for the default Rust TUI).
          </p>
        </div>

        <div className="mt-10 rounded-xl border border-border bg-card overflow-hidden">
          <div
            role="tablist"
            aria-label="Install commands"
            className="flex flex-wrap items-center gap-1 border-b border-border bg-secondary/60 p-2"
          >
            {INSTALL_TABS.map((t) => (
              <button
                key={t.id}
                type="button"
                role="tab"
                aria-selected={tabId === t.id}
                onClick={() => {
                  setTabId(t.id);
                  setCopied(false);
                }}
                className={cn(
                  "rounded-md px-3 py-1.5 text-xs font-mono transition-colors cursor-pointer",
                  tabId === t.id
                    ? "bg-background text-foreground font-medium shadow-xs border border-border"
                    : "text-muted-foreground hover:text-foreground",
                )}
              >
                {t.label}
              </button>
            ))}
          </div>

          <div className="flex flex-col gap-4 p-5 sm:p-6">
            <div className="flex flex-wrap items-start justify-between gap-3">
              <p className="text-xs sm:text-sm text-muted-foreground max-w-2xl leading-relaxed">
                {active.note}
              </p>
              <button
                type="button"
                onClick={handleCopy}
                className="inline-flex items-center gap-1.5 rounded-md border border-border bg-background px-3 py-1.5 text-xs font-mono text-foreground hover:bg-accent transition-colors cursor-pointer shrink-0"
              >
                {copied ? <Check className="size-3.5 text-good" /> : <Copy className="size-3.5" />}
                {copied ? "Copied" : "Copy"}
              </button>
            </div>

            <div className="relative rounded-lg border border-border bg-background p-4">
              <div className="mb-2 flex items-center gap-2 text-[11px] font-mono text-muted-foreground">
                <Terminal className="size-3.5 text-brand-coral" />
                <span>sh</span>
              </div>
              <pre className="overflow-x-auto font-mono text-xs sm:text-sm leading-relaxed text-foreground">
                <code>{active.command}</code>
              </pre>
            </div>
          </div>
        </div>
      </div>
    </section>
  );
}
