import { useEffect, useState } from "react";
import {
  ArrowRight,
  ArrowUpRight,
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
import {
  AUDIENCE_COPY,
  CLOSING_CTA_COPY,
  COMPARISON_COPY,
  FAQ_COPY,
  HERO_COPY,
  PILLARS_COPY,
  PIPELINE_COPY,
  R_CLASSES_COPY,
  SITE_LINKS,
  SURFACES_COPY,
} from "./content/landingContent";

const PILLAR_ICONS = {
  proxy: Shield,
  policy: Layers,
  ledger: KeyRound,
  replay: History,
} as const;

const AUDIENCE_ICONS = {
  engineers: Cpu,
  security: ShieldCheck,
  solo: Users,
} as const;

const SURFACE_ICONS = {
  tui: TerminalSquare,
  web: FileCheck2,
  apple: Smartphone,
} as const;

export default function App() {
  const [dark, setDark] = useState(true);
  const [mobileMenu, setMobileMenu] = useState(false);

  useEffect(() => {
    document.documentElement.classList.toggle("dark", dark);
  }, [dark]);

  return (
    <div className="min-h-screen bg-background text-foreground">
      <a
        href="#main"
        className="sr-only focus:not-sr-only focus:fixed focus:top-3 focus:left-3 focus:z-50 focus:rounded-md focus:bg-primary focus:px-3 focus:py-2 focus:text-sm focus:text-primary-foreground"
      >
        Skip to content
      </a>

      {/* Header */}
      <header className="sticky top-0 z-40 border-b border-border/80 bg-background/85 backdrop-blur-md">
        <div className="mx-auto flex h-16 max-w-6xl items-center justify-between px-4 sm:px-6">
          <a
            href="#"
            className="flex items-center gap-2.5 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring rounded-md"
          >
            <NomoMark className="size-7" />
            <span className="font-mono text-sm font-semibold tracking-wider">NOMO</span>
            <span className="hidden sm:inline-block rounded border border-border bg-secondary px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground">
              v1.0.1 beta
            </span>
          </a>

          <nav aria-label="Primary" className="hidden md:flex items-center gap-6 text-sm text-muted-foreground">
            <a href="#what" className="hover:text-foreground transition-colors">Architecture</a>
            <a href="#how" className="hover:text-foreground transition-colors">Policy &amp; Ledger</a>
            <a href="#compare" className="hover:text-foreground transition-colors">Comparison</a>
            <a href="#surfaces" className="hover:text-foreground transition-colors">Surfaces</a>
            <a href="#install" className="hover:text-foreground transition-colors">Install</a>
            <a href="#faq" className="hover:text-foreground transition-colors">FAQ</a>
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
              href={SITE_LINKS.github}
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
              <a href="#compare" onClick={() => setMobileMenu(false)} className="py-1 text-muted-foreground hover:text-foreground">Comparison</a>
              <a href="#surfaces" onClick={() => setMobileMenu(false)} className="py-1 text-muted-foreground hover:text-foreground">Surfaces</a>
              <a href="#install" onClick={() => setMobileMenu(false)} className="py-1 text-muted-foreground hover:text-foreground">Install</a>
              <a href="#faq" onClick={() => setMobileMenu(false)} className="py-1 text-muted-foreground hover:text-foreground">FAQ</a>
              <a
                href={SITE_LINKS.github}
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
                  <span>{HERO_COPY.eyebrow}</span>
                </div>

                <h1 className="font-serif text-5xl sm:text-6xl lg:text-[4.25rem] leading-[1.03] tracking-tight text-foreground">
                  {HERO_COPY.headlineLead}
                  <span className="italic text-brand-coral">{HERO_COPY.headlineAccent}</span>
                  {HERO_COPY.headlineTail}
                </h1>

                <p className="text-base sm:text-lg text-muted-foreground leading-relaxed max-w-xl">
                  {HERO_COPY.subheadline}
                </p>

                <div className="flex flex-wrap items-center gap-3 pt-1">
                  <a
                    href="#install"
                    className="inline-flex items-center gap-2 rounded-md bg-primary px-5 py-2.5 text-sm font-medium text-primary-foreground hover:bg-primary/90 transition-colors"
                  >
                    {HERO_COPY.primaryCta}
                    <ArrowRight className="size-4" />
                  </a>
                  <a
                    href={SITE_LINKS.github}
                    target="_blank"
                    rel="noreferrer"
                    className="inline-flex items-center gap-2 rounded-md border border-border bg-card px-5 py-2.5 text-sm font-medium text-foreground hover:bg-accent transition-colors"
                  >
                    <Github className="size-4" />
                    {HERO_COPY.secondaryCta}
                  </a>
                </div>

                <div className="flex flex-wrap items-center gap-x-5 gap-y-2 pt-2 text-xs font-mono text-muted-foreground">
                  {HERO_COPY.highlights.map((h) => (
                    <span key={h}>• {h}</span>
                  ))}
                </div>
              </div>

              <div className="lg:col-span-6 flex flex-col gap-4">
                <HeroDecisionDemo />

                <div className="rounded-xl border border-dashed border-brand-teal/50 bg-secondary/40 p-4">
                  <div className="flex items-center justify-between gap-2 text-xs font-mono">
                    <span className="text-brand-teal font-semibold">
                      {HERO_COPY.studioHeroSlotTitle}
                    </span>
                    <span className="text-muted-foreground">{HERO_COPY.studioHeroSlotSpec}</span>
                  </div>
                  <p className="mt-1.5 text-xs text-muted-foreground">
                    {HERO_COPY.studioHeroSlotNote}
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
                {PILLARS_COPY.eyebrow}
              </span>
              <h2 className="font-serif text-3xl sm:text-5xl tracking-tight text-foreground">
                {PILLARS_COPY.title}
              </h2>
              <p className="text-sm sm:text-base text-muted-foreground leading-relaxed">
                {PILLARS_COPY.subtitle}
              </p>
            </div>

            <div className="mt-12 grid gap-5 sm:grid-cols-2">
              {PILLARS_COPY.items.map((p) => {
                const Icon = PILLAR_ICONS[p.id];
                return (
                  <div
                    key={p.id}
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

        {/* How it works */}
        <section id="how" className="border-t border-border bg-secondary/30 py-20 sm:py-24">
          <div className="mx-auto max-w-6xl px-4 sm:px-6">
            <div className="flex flex-col gap-3 max-w-2xl">
              <span className="font-mono text-xs uppercase tracking-widest text-brand-teal">
                {PIPELINE_COPY.eyebrow}
              </span>
              <h2 className="font-serif text-3xl sm:text-5xl tracking-tight text-foreground">
                {PIPELINE_COPY.title}
              </h2>
              <p className="text-sm sm:text-base text-muted-foreground leading-relaxed">
                {PIPELINE_COPY.subtitle}
              </p>
            </div>

            <div className="mt-12 grid gap-5 lg:grid-cols-3">
              {PIPELINE_COPY.stages.map((item) => (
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

            {/* R0 to R3 table + Operating postures */}
            <div className="mt-12 grid gap-6 lg:grid-cols-12">
              <div className="lg:col-span-8 rounded-xl border border-border bg-card overflow-hidden">
                <div className="border-b border-border bg-secondary/50 px-5 py-3.5">
                  <h3 className="text-sm font-semibold text-foreground">
                    What can you undo? R0 to R3 Reversibility Classes
                  </h3>
                </div>
                <div className="divide-y divide-border">
                  {R_CLASSES_COPY.map((r) => (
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

        {/* Factual Comparison */}
        <section id="compare" className="border-t border-border py-20 sm:py-24">
          <div className="mx-auto max-w-6xl px-4 sm:px-6">
            <div className="flex flex-col gap-3 max-w-2xl">
              <span className="font-mono text-xs uppercase tracking-widest text-brand-coral">
                {COMPARISON_COPY.eyebrow}
              </span>
              <h2 className="font-serif text-3xl sm:text-5xl tracking-tight text-foreground">
                {COMPARISON_COPY.title}
              </h2>
              <p className="text-sm sm:text-base text-muted-foreground leading-relaxed">
                {COMPARISON_COPY.subtitle}
              </p>
            </div>

            <div className="mt-10 overflow-x-auto rounded-xl border border-border bg-card">
              <table className="w-full text-left text-xs sm:text-sm">
                <thead className="border-b border-border bg-secondary/50 font-mono text-[11px] uppercase text-muted-foreground">
                  <tr>
                    <th className="p-4">Dimension</th>
                    <th className="p-4">Prompt instructions</th>
                    <th className="p-4">Full database restore</th>
                    <th className="p-4 text-foreground">NOMO</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-border">
                  {COMPARISON_COPY.rows.map((row) => (
                    <tr key={row.dimension}>
                      <td className="p-4 font-medium text-foreground">{row.dimension}</td>
                      <td className="p-4 text-muted-foreground">{row.prompts}</td>
                      <td className="p-4 text-muted-foreground">{row.fullRestore}</td>
                      <td className="p-4 font-medium text-foreground">{row.nomo}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>

            <div className="mt-4 flex items-center justify-between flex-wrap gap-2 text-xs text-muted-foreground">
              <span>{COMPARISON_COPY.whitepaperNote}</span>
              <a
                href={SITE_LINKS.whitepaper}
                target="_blank"
                rel="noreferrer"
                className="inline-flex items-center gap-1 font-mono text-primary hover:underline"
              >
                Read whitepaper <ArrowUpRight className="size-3.5" />
              </a>
            </div>
          </div>
        </section>

        {/* Who it's for */}
        <section className="border-t border-border bg-secondary/30 py-20 sm:py-24">
          <div className="mx-auto max-w-6xl px-4 sm:px-6">
            <div className="flex flex-col gap-3 max-w-2xl">
              <span className="font-mono text-xs uppercase tracking-widest text-brand-teal">
                {AUDIENCE_COPY.eyebrow}
              </span>
              <h2 className="font-serif text-3xl sm:text-5xl tracking-tight text-foreground">
                {AUDIENCE_COPY.title}
              </h2>
            </div>

            <div className="mt-12 grid gap-5 md:grid-cols-3">
              {AUDIENCE_COPY.items.map((a) => {
                const Icon = AUDIENCE_ICONS[a.id];
                return (
                  <div key={a.id} className="flex flex-col gap-3 rounded-xl border border-border bg-card p-6">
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
        <section id="surfaces" className="border-t border-border py-20 sm:py-24">
          <div className="mx-auto max-w-6xl px-4 sm:px-6">
            <div className="flex flex-col gap-3 max-w-2xl">
              <span className="font-mono text-xs uppercase tracking-widest text-brand-coral">
                {SURFACES_COPY.eyebrow}
              </span>
              <h2 className="font-serif text-3xl sm:text-5xl tracking-tight text-foreground">
                {SURFACES_COPY.title}
              </h2>
              <p className="text-sm sm:text-base text-muted-foreground leading-relaxed">
                {SURFACES_COPY.subtitle}
              </p>
            </div>

            <div className="mt-12 grid gap-5 md:grid-cols-3">
              {SURFACES_COPY.items.map((s) => {
                const Icon = SURFACE_ICONS[s.id];
                return (
                  <div key={s.id} className="flex flex-col justify-between gap-4 rounded-xl border border-border bg-card p-6">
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

            <div className="mt-8 rounded-xl border border-dashed border-brand-coral/50 bg-card/60 p-6 text-center">
              <p className="font-mono text-xs font-semibold text-brand-coral">
                {SURFACES_COPY.studioSlotTitle}
              </p>
              <p className="mt-1.5 text-xs text-muted-foreground max-w-xl mx-auto">
                {SURFACES_COPY.studioSlotNote}
              </p>
            </div>
          </div>
        </section>

        {/* Install Section */}
        <InstallSection />

        {/* FAQ & Honest Limits */}
        <section id="faq" className="border-t border-border bg-secondary/30 py-20 sm:py-24">
          <div className="mx-auto max-w-4xl px-4 sm:px-6">
            <div className="flex flex-col gap-3">
              <span className="font-mono text-xs uppercase tracking-widest text-brand-teal">
                {FAQ_COPY.eyebrow}
              </span>
              <h2 className="font-serif text-3xl sm:text-5xl tracking-tight text-foreground">
                {FAQ_COPY.title}
              </h2>
            </div>

            <div className="mt-10 grid gap-4">
              {FAQ_COPY.items.map((item) => (
                <div key={item.q} className="rounded-xl border border-border bg-card p-5 sm:p-6">
                  <h3 className="text-base font-semibold text-foreground">{item.q}</h3>
                  <p className="mt-2 text-sm text-muted-foreground leading-relaxed">{item.a}</p>
                </div>
              ))}
            </div>
          </div>
        </section>

        {/* Closing CTA (GitHub / Docs / Install - no newsletter stub) */}
        <section className="border-t border-border py-20 sm:py-24">
          <div className="mx-auto max-w-3xl px-4 sm:px-6 text-center">
            <span className="font-mono text-xs uppercase tracking-widest text-brand-coral">
              {CLOSING_CTA_COPY.eyebrow}
            </span>
            <h2 className="mt-3 font-serif text-3xl sm:text-5xl tracking-tight text-foreground">
              {CLOSING_CTA_COPY.title}
            </h2>
            <p className="mt-4 text-sm sm:text-base text-muted-foreground leading-relaxed">
              {CLOSING_CTA_COPY.subtitle}
            </p>
            <div className="mt-8 flex flex-wrap items-center justify-center gap-3">
              <a
                href="#install"
                className="inline-flex items-center gap-2 rounded-md bg-primary px-5 py-2.5 text-sm font-medium text-primary-foreground hover:bg-primary/90 transition-colors"
              >
                {CLOSING_CTA_COPY.primaryLabel}
                <ArrowRight className="size-4" />
              </a>
              <a
                href={SITE_LINKS.github}
                target="_blank"
                rel="noreferrer"
                className="inline-flex items-center gap-2 rounded-md border border-border bg-card px-5 py-2.5 text-sm font-medium text-foreground hover:bg-accent transition-colors"
              >
                <Github className="size-4" />
                {CLOSING_CTA_COPY.secondaryLabel}
              </a>
              <a
                href={SITE_LINKS.webDemo}
                target="_blank"
                rel="noreferrer"
                className="inline-flex items-center gap-1.5 rounded-md border border-border bg-background px-4 py-2.5 text-sm font-medium text-muted-foreground hover:text-foreground transition-colors"
              >
                {CLOSING_CTA_COPY.tertiaryLabel}
                <ArrowUpRight className="size-4" />
              </a>
            </div>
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
              Built by David Sak (<a href={SITE_LINKS.founderX} target="_blank" rel="noreferrer" className="underline underline-offset-4 hover:text-foreground">@Dejvyq</a> · <a href={SITE_LINKS.founderSite} target="_blank" rel="noreferrer" className="underline underline-offset-4 hover:text-foreground">dsak.tech</a>). Open governance spine licensed under Apache-2.0.
            </p>
          </div>

          <div className="flex flex-wrap items-center gap-5 text-xs text-muted-foreground">
            <a href={SITE_LINKS.github} target="_blank" rel="noreferrer" className="inline-flex items-center gap-1 hover:text-foreground">
              GitHub <ArrowUpRight className="size-3" />
            </a>
            <a href={SITE_LINKS.handbookEn} target="_blank" rel="noreferrer" className="inline-flex items-center gap-1 hover:text-foreground">
              Handbook <ArrowUpRight className="size-3" />
            </a>
            <a href={SITE_LINKS.handbookCs} target="_blank" rel="noreferrer" className="inline-flex items-center gap-1 hover:text-foreground">
              Česky <ArrowUpRight className="size-3" />
            </a>
            <a href={SITE_LINKS.whitepaper} target="_blank" rel="noreferrer" className="inline-flex items-center gap-1 hover:text-foreground">
              Whitepaper <ArrowUpRight className="size-3" />
            </a>
            <a href={SITE_LINKS.security} target="_blank" rel="noreferrer" className="inline-flex items-center gap-1 hover:text-foreground">
              Security <ArrowUpRight className="size-3" />
            </a>
            <a href={SITE_LINKS.license} target="_blank" rel="noreferrer" className="inline-flex items-center gap-1 hover:text-foreground">
              Apache-2.0 <ArrowUpRight className="size-3" />
            </a>
          </div>
        </div>
      </footer>
    </div>
  );
}
