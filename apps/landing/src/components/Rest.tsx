import { useState } from "react";
import { motion, useMotionTemplate, useMotionValue } from "motion/react";
import * as Tabs from "@radix-ui/react-tabs";
import * as Accordion from "@radix-ui/react-accordion";
import { toast } from "sonner";
import { siApple, siRust, siTypescript, type SimpleIcon } from "simple-icons";
import { ArrowCounterClockwise, Code as Code2, Copy, Devices as DevicesIcon, DownloadSimple, Info, LinkSimple, PlugsConnected, Plus, ShieldCheck, SlidersHorizontal, TerminalWindow, UsersThree } from "@phosphor-icons/react";
import { AUDIENCE_COPY, FAQ_COPY, PILLARS_COPY, SURFACES_COPY } from "@/content/landingContent";
import { Reveal } from "./fx";
import { Heading } from "./Heading";
import { Code, Window } from "./Frame";

function Spotlight({ children, className = "" }: { children: React.ReactNode; className?: string }) {
  const x = useMotionValue(-400);
  const y = useMotionValue(-400);
  const bg = useMotionTemplate`radial-gradient(320px circle at ${x}px ${y}px, rgba(255,112,94,0.14), transparent 70%)`;
  return (
    <div className={`group relative overflow-hidden rounded-lg border border-border bg-card/90 ${className}`}
      onPointerMove={(e) => { const r = e.currentTarget.getBoundingClientRect(); x.set(e.clientX - r.left); y.set(e.clientY - r.top); }}>
      <motion.div className="pointer-events-none absolute inset-0 opacity-0 transition-opacity group-hover:opacity-100" style={{ background: bg }} />
      <div className="relative h-full p-6 sm:p-8">{children}</div>
    </div>
  );
}

/** A different moving picture for each part of the spine, so no two tiles look alike. */
function Picture({ id }: { id: string }) {
  if (id === "proxy")
    return (
      <div className="flex items-center gap-3 font-mono text-xs">
        <span className="rounded-lg border border-border px-3 py-2">agent</span>
        <span className="relative h-px flex-1 bg-border"><motion.i className="absolute -top-1 size-2 bg-foreground" animate={{ left: ["0%", "100%"] }} transition={{ duration: 1.6, repeat: Infinity, ease: "linear" }} /></span>
        <span className="rounded-lg bg-primary px-3 py-2 font-semibold text-primary-foreground">NOMO</span>
        <span className="relative h-px flex-1 bg-border"><motion.i className="absolute -top-1 size-2 bg-good" animate={{ left: ["0%", "100%"] }} transition={{ duration: 1.6, repeat: Infinity, ease: "linear", delay: 0.8 }} /></span>
        <span className="rounded-lg border border-border px-3 py-2">MCP</span>
      </div>
    );
  if (id === "policy")
    return (
      <div className="flex h-16 items-end gap-1">
        {Array.from({ length: 24 }, (_, k) => (
          <motion.span key={k} className="flex-1 rounded-sm" style={{ backgroundColor: k < 9 ? "#30b45a" : k < 15 ? "#00a9bd" : k < 19 ? "#ee985e" : "#e5484d" }} animate={{ height: ["25%", "100%", "25%"] }} transition={{ duration: 2.4, repeat: Infinity, delay: k * 0.08 }} />
        ))}
      </div>
    );
  if (id === "ledger")
    return (
      <div className="flex items-center overflow-hidden">
        <motion.div className="flex" animate={{ x: ["0%", "-50%"] }} transition={{ duration: 14, repeat: Infinity, ease: "linear" }}>
          {Array.from({ length: 16 }, (_, k) => (
            <span key={k} className="flex items-center">
              <span className="whitespace-nowrap rounded-md border border-border bg-background px-3 py-2 font-mono text-xs">#{String(141 + (k % 8)).padStart(4, "0")}</span>
              <span className="h-px w-5 bg-brand-teal" />
            </span>
          ))}
        </motion.div>
      </div>
    );
  return (
    <div className="grid grid-cols-2 gap-3 font-mono text-xs">
      <div className="rounded-lg border border-border p-3">before-image<br /><span className="text-good">status: draft</span></div>
      <motion.div className="rounded-lg border p-3" animate={{ borderColor: ["var(--border)", "#e5484d", "#e5484d", "var(--border)"] }} transition={{ duration: 3.5, repeat: Infinity }}>live row<br /><motion.span className="text-destructive" animate={{ opacity: [0, 1, 1, 0] }} transition={{ duration: 3.5, repeat: Infinity }}>drift, replay refused</motion.span></motion.div>
    </div>
  );
}

export function Spine() {
  const span = ["lg:col-span-7", "lg:col-span-5", "lg:col-span-5", "lg:col-span-7"];
  return (
    <section id="what" className="py-16 sm:py-32">
      <div className="wrap">
        <Heading icon={ShieldCheck} label="Architecture" title={`${PILLARS_COPY.title}.`} sub={PILLARS_COPY.subtitle} />
        <div className="mt-14 grid grid-cols-1 gap-4 lg:grid-cols-12">
          {PILLARS_COPY.items.map((p, k) => (
            <Reveal key={p.id} delay={(k % 2) * 0.1} className={`min-w-0 ${span[k]}`}>
              <Spotlight className="h-full">
                <div className="flex h-full flex-col justify-between gap-10">
                  <Picture id={p.id} />
                  <div><h3 className="flex items-start gap-3 text-2xl font-semibold tracking-tight">{(() => { const I = PILLAR_ICONS[k]; return <I size={28} weight="duotone" className="mt-0.5 shrink-0 text-primary" />; })()}{p.title}</h3><p className="mt-2 text-sm leading-relaxed text-muted-foreground">{p.desc}</p></div>
                </div>
              </Spotlight>
            </Reveal>
          ))}
        </div>
      </div>
    </section>
  );
}

export function Audience() {
  return (
    <section className="border-t border-border py-16 sm:py-24">
      <div className="wrap">
        <Heading icon={UsersThree} label="Who it is for" title={`${AUDIENCE_COPY.title}.`} />
        <ul className="mt-12">
          {AUDIENCE_COPY.items.map((a) => (
            <motion.li key={a.id} initial="rest" whileHover="hover" className="relative grid gap-3 border-t border-border py-8 md:grid-cols-[1fr_1fr]">
              <motion.span className="absolute -top-px left-0 h-px bg-primary" variants={{ rest: { width: "0%" }, hover: { width: "100%" } }} transition={{ duration: 0.5 }} />
              <h3 className="flex items-start gap-4 text-2xl font-semibold tracking-tight sm:text-3xl">
                {(() => { const I = AUDIENCE_ICONS[AUDIENCE_COPY.items.indexOf(a)] ?? UsersThree; return <I size={34} weight="duotone" className="shrink-0 text-primary" />; })()}
                {a.role}
              </h3>
              <p className="max-w-lg text-muted-foreground">{a.desc}</p>
            </motion.li>
          ))}
        </ul>
      </div>
    </section>
  );
}

const PILLAR_ICONS = [PlugsConnected, SlidersHorizontal, LinkSimple, ArrowCounterClockwise];
const AUDIENCE_ICONS = [Code2, ShieldCheck, TerminalWindow];

const Brand = ({ icon }: { icon: SimpleIcon }) => (
  <svg viewBox="0 0 24 24" className="size-10 fill-current" role="img" aria-label={icon.title}><path d={icon.path} /></svg>
);

export function Surfaces() {
  const [open, setOpen] = useState(0);
  const logos = [siRust, siTypescript, siApple];
  return (
    <section id="surfaces" className="border-t border-border py-16 sm:py-32">
      <div className="wrap">
        <Heading icon={DevicesIcon} label="Surfaces" title="Approve from where you work." sub={SURFACES_COPY.subtitle} />
        <div className="mt-12 flex flex-col gap-3 lg:h-[24rem] lg:flex-row">
          {SURFACES_COPY.items.map((s, k) => (
            <motion.button key={s.id} type="button" layout onClick={() => setOpen(k)} onPointerEnter={(e) => e.pointerType === "mouse" && setOpen(k)} aria-expanded={open === k}
              className={`flex min-w-0 cursor-pointer flex-col justify-between gap-8 overflow-hidden rounded-lg border p-7 text-left transition-colors ${open === k ? "border-primary/60 bg-card lg:flex-[2.6]" : "border-border bg-secondary/50 lg:flex-1"}`} transition={{ type: "spring", stiffness: 210, damping: 26 }}>
              <motion.span layout="position" animate={{ rotate: open === k ? 0 : -8, scale: open === k ? 1.15 : 1 }} className="w-fit"><Brand icon={logos[k]} /></motion.span>
              <motion.span layout="position" className="block">
                <span className="block text-2xl font-semibold tracking-tight">{s.title}</span>
                <span className={`mt-3 block text-sm leading-relaxed text-muted-foreground ${open === k ? "" : "lg:hidden"}`}>{s.desc}</span>
                <code className="mt-4 block font-mono text-xs text-brand-teal">{s.cmd}</code>
              </motion.span>
            </motion.button>
          ))}
        </div>
      </div>
    </section>
  );
}

export const SIM_COMMAND = `git clone --depth 1 https://github.com/Dawe583/nomo.git
cd nomo
pnpm install --frozen-lockfile
node scripts/src/moment.mjs`;

// Commands taken from the repository README.
const INSTALL = [
  { id: "sim", label: "Simulation", note: "Scripted Postgres delete, no database. Needs Node.js 24+, pnpm 10 and Git.", cmd: SIM_COMMAND },
  { id: "cli", label: "Install CLI", note: "Installs into ~/.local/share/nomo-cli and writes a launcher at ~/.local/bin/nomo.", cmd: `git clone --depth 1 https://github.com/Dawe583/nomo.git "$HOME/.local/share/nomo-cli"\nbash "$HOME/.local/share/nomo-cli/scripts/install-nomo.sh"` },
  { id: "ui", label: "TUI and Web", note: "Run from your checkout. The Rust TUI needs Cargo.", cmd: `pnpm tui:rs && pnpm tui\npnpm tui --frontend ts\npnpm gui` },
  { id: "verify", label: "Verifier", note: "Standalone, zero dependencies.", cmd: `node packages/verifier/verify-ledger.mjs ledger-bundle.jsonl --public-key "$PUBLIC_KEY_SPKI"` },
  { id: "apple", label: "Swift", note: "macOS only, needs XcodeGen.", cmd: `pnpm apple:project\npnpm apple:project:check` },
];

export const copyText = (t: string) => navigator.clipboard.writeText(t).then(() => toast("Copied to clipboard"), () => toast("Could not copy. Select the text instead."));

export function Install() {
  const [tab, setTab] = useState("sim");
  return (
    <section id="install" className="border-t border-border py-16 sm:py-32">
      <div className="wrap grid grid-cols-1 gap-10 lg:grid-cols-[2fr_3fr]">
        <div>
          <Heading icon={DownloadSimple} label="Install" title="Run it from source." sub="Local beta from the public Apache-2.0 repository. No account and no cloud dependency." />
        </div>
        <Tabs.Root value={tab} onValueChange={setTab} className="min-w-0">
          <Window title={`~/nomo / ${INSTALL.find((t) => t.id === tab)!.label.toLowerCase()}`}
            meta={<button type="button" onClick={() => copyText(INSTALL.find((t) => t.id === tab)!.cmd)} className="flex cursor-pointer items-center gap-1.5 hover:text-white max-sm:hidden"><Copy size={14} />Copy</button>}
            status={<span className="leading-5">{INSTALL.find((t) => t.id === tab)!.note}</span>}>
            <Tabs.List className="flex flex-wrap border-b border-white/10 font-mono text-xs sm:flex-nowrap sm:overflow-x-auto">
              {INSTALL.map((t) => (
                <Tabs.Trigger key={t.id} value={t.id} className="relative min-h-11 flex-auto cursor-pointer border-r border-white/10 px-4 py-3 max-sm:border-b sm:flex-none sm:shrink-0 text-neutral-500 hover:text-neutral-200 data-[state=active]:bg-white/[0.05] data-[state=active]:text-white">
                  {t.label}
                  {tab === t.id && <motion.span layoutId="ins" className="absolute inset-x-0 top-0 h-0.5 bg-[#ff705e]" />}
                </Tabs.Trigger>
              ))}
            </Tabs.List>
            {INSTALL.map((t) => (
              <Tabs.Content key={t.id} value={t.id} className="min-h-44">
                <motion.div initial={{ opacity: 0, y: 8 }} animate={{ opacity: 1, y: 0 }}><Code code={t.cmd} prompt /></motion.div>
              </Tabs.Content>
            ))}
            <div className="px-3 pb-3 sm:hidden">
              <button type="button" onClick={() => copyText(INSTALL.find((t) => t.id === tab)!.cmd)} className="flex min-h-12 w-full cursor-pointer items-center justify-center gap-2 rounded-md border border-white/15 font-mono text-sm text-neutral-200"><Copy size={16} />Copy commands</button>
            </div>
          </Window>
        </Tabs.Root>
      </div>
    </section>
  );
}

export function Faq() {
  return (
    <section id="faq" className="border-t border-border py-16 sm:py-32">
      <div className="wrap grid gap-10 lg:grid-cols-[2fr_3fr]">
        <div><Heading icon={Info} label="FAQ" title="The limits, plainly." /></div>
        <Accordion.Root type="single" collapsible>
          {FAQ_COPY.items.map((f) => (
            <Accordion.Item key={f.q} value={f.q} className="border-b border-border">
              <Accordion.Header>
                <Accordion.Trigger className="group flex w-full cursor-pointer items-center justify-between gap-4 py-6 text-left text-lg font-medium">
                  {f.q}
                  <Plus size={20} className="shrink-0 transition-transform duration-300 group-data-[state=open]:rotate-45" />
                </Accordion.Trigger>
              </Accordion.Header>
              <Accordion.Content className="acc-content"><p className="pb-6 leading-relaxed text-muted-foreground">{f.a}</p></Accordion.Content>
            </Accordion.Item>
          ))}
        </Accordion.Root>
      </div>
    </section>
  );
}
