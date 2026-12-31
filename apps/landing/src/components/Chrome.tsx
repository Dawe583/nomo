import { useEffect, useRef, useState } from "react";
import { AnimatePresence, motion, useReducedMotion, useScroll, useSpring, useTransform, type MotionValue } from "motion/react";
import { Command } from "cmdk";
import { GithubLogo, List, MagnifyingGlass, Moon, Sun, X } from "@phosphor-icons/react";
import { SITE_LINKS } from "@/content/landingContent";
import { NomoMark } from "./NomoMark";
import { copyText, SIM_COMMAND } from "./Rest";

const NAV = [["product", "Product"], ["what", "Architecture"], ["how", "Pipeline"], ["compare", "Comparison"], ["surfaces", "Surfaces"], ["install", "Install"], ["faq", "FAQ"]] as const;

export const jump = (id: string) => document.getElementById(id)?.scrollIntoView({ behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" });

export function Nav({ dark, toggle }: { dark: boolean; toggle: () => void }) {
  const [menu, setMenu] = useState(false);
  const [cmd, setCmd] = useState(false);
  const [current, setCurrent] = useState("");
  const { scrollYProgress } = useScroll();
  useEffect(() => {
    const key = (e: KeyboardEvent) => { if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") { e.preventDefault(); setCmd((o) => !o); } };
    addEventListener("keydown", key);
    const io = new IntersectionObserver((es) => es.forEach((e) => e.isIntersecting && setCurrent(e.target.id)), { rootMargin: "-45% 0px -50% 0px" });
    NAV.forEach(([id]) => { const el = document.getElementById(id); if (el) io.observe(el); });
    return () => { removeEventListener("keydown", key); io.disconnect(); };
  }, []);
  const run = (f: () => void) => { setCmd(false); setTimeout(f, 60); };
  const btn = "inline-flex size-10 cursor-pointer items-center justify-center rounded-md border border-border lift";
  return (
    <header className="sticky top-0 z-40 border-b border-border/60 bg-background/80 backdrop-blur-xl">
      <div className="wrap flex h-16 items-center justify-between">
        <a href="#" className="flex items-center gap-2.5"><NomoMark className="size-7" /><span className="font-mono text-sm font-semibold tracking-wider">NOMO</span></a>
        <nav aria-label="Primary" className="hidden items-center text-sm lg:flex">
          {NAV.map(([id, l]) => (
            <a key={id} href={`#${id}`} className={`relative px-3 py-2 ${current === id ? "text-foreground" : "text-muted-foreground hover:text-foreground"}`}>
              {current === id && <motion.span layoutId="nav" className="absolute inset-0 rounded-md bg-secondary" />}
              <span className="relative">{l}</span>
            </a>
          ))}
        </nav>
        <div className="flex items-center gap-2">
          <button type="button" onClick={() => setCmd(true)} aria-label="Open command menu" className={btn}><MagnifyingGlass size={17} /></button>
          <button type="button" onClick={toggle} aria-label={dark ? "Switch to light mode" : "Switch to dark mode"} className={btn}>{dark ? <Sun size={17} /> : <Moon size={17} />}</button>
          <a href={SITE_LINKS.github} target="_blank" rel="noreferrer" aria-label="NOMO on GitHub" className={`${btn} max-sm:hidden`}><GithubLogo size={18} weight="fill" /></a>
          <button type="button" onClick={() => setMenu((m) => !m)} aria-label="Toggle menu" aria-expanded={menu} className={`${btn} lg:hidden`}>{menu ? <X size={18} /> : <List size={18} />}</button>
        </div>
      </div>
      <motion.div className="h-px origin-left bg-primary" style={{ scaleX: scrollYProgress }} />
      <AnimatePresence>
        {menu && (
          <motion.div initial={{ height: 0 }} animate={{ height: "auto" }} exit={{ height: 0 }} className="overflow-hidden bg-background lg:hidden">
            <div className="wrap flex flex-col py-3">
              {NAV.map(([id, l], k) => (
                <motion.a key={id} href={`#${id}`} onClick={() => setMenu(false)} initial={{ x: -20, opacity: 0 }} animate={{ x: 0, opacity: 1 }} transition={{ delay: k * 0.04 }} className="py-2.5 text-2xl font-semibold tracking-tight">{l}</motion.a>
              ))}
              <a href={SITE_LINKS.github} target="_blank" rel="noreferrer" className="py-2.5 text-primary">GitHub repository</a>
            </div>
          </motion.div>
        )}
      </AnimatePresence>
      <Command.Dialog open={cmd} onOpenChange={setCmd} label="Command menu">
        <div className="overflow-hidden rounded-lg border border-border bg-card shadow-2xl">
          <Command.Input placeholder="Jump to a section or run an action" className="w-full border-b border-border bg-transparent px-4 py-4 outline-none" />
          <Command.List className="max-h-72 overflow-auto p-2 text-sm text-muted-foreground">
            <Command.Empty className="p-4">No match.</Command.Empty>
            {NAV.map(([id, l]) => <Command.Item key={id} onSelect={() => run(() => jump(id))} className="cursor-pointer rounded-lg px-3 py-2.5">{l}</Command.Item>)}
            <Command.Item onSelect={() => run(() => copyText(SIM_COMMAND))} className="cursor-pointer rounded-lg px-3 py-2.5">Copy simulation commands</Command.Item>
            <Command.Item onSelect={() => run(toggle)} className="cursor-pointer rounded-lg px-3 py-2.5">Switch theme</Command.Item>
            <Command.Item onSelect={() => run(() => { location.href = SITE_LINKS.github; })} className="cursor-pointer rounded-lg px-3 py-2.5">Open GitHub</Command.Item>
          </Command.List>
        </div>
      </Command.Dialog>
    </header>
  );
}

// Each letter of the footer wordmark rises in turn as the word scrolls into view.
const LETTERS = "NOMO".split("");
const RISE = 0.5, STAGGER = 0.08, TOTAL = RISE + STAGGER * (LETTERS.length - 1);

function Letter({ c, k, progress }: { c: string; k: number; progress: MotionValue<number> }) {
  const reduce = useReducedMotion();
  const y = useTransform(progress, (p) => {
    const t = Math.min(1, Math.max(0, (p * TOTAL - k * STAGGER) / RISE));
    return `${reduce ? 0 : (1 - t) ** 4 * 110}%`;
  });
  return <motion.span className="inline-block" style={{ y }}>{c}</motion.span>;
}

export function Footer() {
  const word = useRef<HTMLDivElement>(null);
  const { scrollYProgress } = useScroll({ target: word, offset: ["start end", "end end"] });
  const progress = useSpring(scrollYProgress, { stiffness: 80, damping: 20, mass: 0.5, restDelta: 0.001 });
  const links = [["GitHub", SITE_LINKS.github], ["Handbook", SITE_LINKS.handbookEn], ["Česky", SITE_LINKS.handbookCs], ["Whitepaper", SITE_LINKS.whitepaper], ["Security", SITE_LINKS.security], ["Apache-2.0", SITE_LINKS.license]];
  return (
    <footer className="overflow-hidden border-t border-border pt-16">
      <div className="wrap flex flex-col gap-8 md:flex-row md:justify-between">
        <p className="max-w-sm text-sm text-muted-foreground">Built by David Sak (<a className="underline" href={SITE_LINKS.founderX}>@Dejvyq</a>, <a className="underline" href={SITE_LINKS.founderSite}>dsak.tech</a>). Open governance spine licensed under Apache-2.0.</p>
        <div className="flex flex-wrap gap-x-6 gap-y-3 text-sm">{links.map(([l, h]) => <a key={l} href={h} target="_blank" rel="noreferrer" className="hover:text-primary">{l}</a>)}</div>
      </div>
      <div ref={word} className="mt-10 flex justify-center overflow-hidden text-[27vw] font-bold leading-[0.8] tracking-[-0.07em]" aria-hidden="true">
        {LETTERS.map((c, k) => <Letter key={k} c={c} k={k} progress={progress} />)}
      </div>
    </footer>
  );
}
