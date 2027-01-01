import { lazy, Suspense, useEffect, useRef, useState } from "react";
import { AnimatePresence, motion, useReducedMotion, useScroll, useSpring, useTransform, type MotionValue } from "motion/react";
import { GithubLogo, List, MagnifyingGlass, Moon, Sun, X } from "@phosphor-icons/react";
import { HERO_COPY, SITE_LINKS } from "@/content/landingContent";
import { NomoMark } from "./NomoMark";

// The command menu (cmdk and its dialog) is fetched the first time it is wanted.
const loadCommandMenu = () => import("./CommandMenu");
const CommandMenu = lazy(loadCommandMenu);

const NAV = [["product", "Product"], ["what", "Architecture"], ["how", "Pipeline"], ["compare", "Comparison"], ["surfaces", "Surfaces"], ["install", "Install"], ["faq", "FAQ"]] as const;

export const jump = (id: string) => document.getElementById(id)?.scrollIntoView({ behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" });

export function Nav({ dark, toggle }: { dark: boolean; toggle: () => void }) {
  const [menu, setMenu] = useState(false);
  const [cmd, setCmd] = useState(false);
  const [current, setCurrent] = useState("");
  const [used, setUsed] = useState(false);
  if (cmd && !used) setUsed(true);
  const { scrollYProgress } = useScroll();
  useEffect(() => {
    const key = (e: KeyboardEvent) => { if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") { e.preventDefault(); setCmd((o) => !o); } };
    addEventListener("keydown", key);
    const io = new IntersectionObserver((es) => es.forEach((e) => e.isIntersecting && setCurrent(e.target.id)), { rootMargin: "-45% 0px -50% 0px" });
    NAV.forEach(([id]) => { const el = document.getElementById(id); if (el) io.observe(el); });
    return () => { removeEventListener("keydown", key); io.disconnect(); };
  }, []);
  // The open phone menu holds the page still, and closes on Escape or on a wide screen.
  useEffect(() => {
    if (!menu) return;
    const root = document.documentElement;
    const close = () => setMenu(false);
    const key = (e: KeyboardEvent) => { if (e.key === "Escape") close(); };
    const wide = matchMedia("(min-width: 1024px)");
    root.style.overflow = "hidden";
    addEventListener("keydown", key);
    wide.addEventListener("change", close);
    return () => { root.style.overflow = ""; removeEventListener("keydown", key); wide.removeEventListener("change", close); };
  }, [menu]);
  // Unlock the page first, then scroll.
  const go = (e: React.MouseEvent, id: string) => {
    e.preventDefault();
    e.stopPropagation();
    setMenu(false);
    history.pushState(null, "", `#${id}`);
    setTimeout(() => jump(id), 30);
  };
  const run = (f: () => void) => { setCmd(false); setTimeout(f, 60); };
  const btn = "inline-flex size-11 sm:size-10 cursor-pointer items-center justify-center rounded-md border border-border lift";
  return (
    <header className={`sticky top-0 z-40 border-b border-border/60 pt-[env(safe-area-inset-top)] backdrop-blur-xl ${menu ? "bg-background" : "bg-background/80"}`}>
      <div className="wrap flex h-16 items-center justify-between">
        <a href="#" onClick={() => setMenu(false)} className="tap flex items-center gap-2.5"><NomoMark className="size-7" /><span className="font-mono text-sm font-semibold tracking-wider">NOMO</span></a>
        <nav aria-label="Primary" className="hidden items-center text-sm lg:flex">
          {NAV.map(([id, l]) => (
            <a key={id} href={`#${id}`} className={`relative px-3 py-2 ${current === id ? "text-foreground" : "text-muted-foreground hover:text-foreground"}`}>
              {current === id && <motion.span layoutId="nav" className="absolute inset-0 rounded-md bg-secondary" />}
              <span className="relative">{l}</span>
            </a>
          ))}
        </nav>
        <div className="flex items-center gap-2">
          <button type="button" onClick={() => setCmd(true)} onPointerEnter={loadCommandMenu} onFocus={loadCommandMenu} aria-label="Open command menu" className={`${btn} max-sm:hidden`}><MagnifyingGlass size={17} /></button>
          <button type="button" onClick={toggle} aria-label={dark ? "Switch to light mode" : "Switch to dark mode"} className={btn}>{dark ? <Sun size={17} /> : <Moon size={17} />}</button>
          <a href={SITE_LINKS.github} target="_blank" rel="noreferrer" aria-label="NOMO on GitHub" className={`${btn} max-sm:hidden`}><GithubLogo size={18} weight="fill" /></a>
          <button type="button" onClick={() => setMenu((m) => !m)} aria-label="Toggle menu" aria-expanded={menu} className={`${btn} lg:hidden`}>{menu ? <X size={18} /> : <List size={18} />}</button>
        </div>
      </div>
      <motion.div className="h-px origin-left bg-primary" style={{ scaleX: scrollYProgress }} />
      <AnimatePresence>
        {menu && (
          <motion.nav aria-label="Menu" data-lenis-prevent initial={{ opacity: 0, y: -8 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: -8 }} transition={{ duration: 0.18 }}
            className="absolute inset-x-0 top-full h-[calc(100dvh-4rem-env(safe-area-inset-top))] overflow-y-auto overscroll-contain bg-background lg:hidden">
            <div className="wrap flex min-h-full flex-col pb-[max(1.5rem,env(safe-area-inset-bottom))] pt-2">
              {NAV.map(([id, l], k) => (
                <motion.a key={id} href={`#${id}`} onClick={(e) => go(e, id)} aria-current={current === id ? "location" : undefined} initial={{ x: -16, opacity: 0 }} animate={{ x: 0, opacity: 1 }} transition={{ delay: k * 0.03 }}
                  className={`flex min-h-14 items-center justify-between border-b border-border text-2xl font-semibold tracking-tight ${current === id ? "text-primary" : ""}`}>
                  {l}<span className="font-mono text-xs font-normal text-muted-foreground" aria-hidden="true">{String(k + 1).padStart(2, "0")}</span>
                </motion.a>
              ))}
              <div className="mt-auto grid gap-3 pt-6">
                <a href="#install" onClick={(e) => go(e, "install")} className="btn-solid flex min-h-12 items-center justify-center rounded-md bg-primary font-semibold text-primary-foreground">{HERO_COPY.primaryCta}</a>
                <a href={SITE_LINKS.github} target="_blank" rel="noreferrer" className="flex min-h-12 items-center justify-center gap-2 rounded-md border border-border font-medium"><GithubLogo size={18} weight="fill" />GitHub repository</a>
              </div>
            </div>
          </motion.nav>
        )}
      </AnimatePresence>
      {used && (
        <Suspense fallback={null}>
          <CommandMenu open={cmd} onOpenChange={setCmd} sections={NAV} run={run} toggle={toggle} />
        </Suspense>
      )}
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
    <footer className="overflow-hidden border-t border-border pb-[env(safe-area-inset-bottom)] pt-12 sm:pt-16">
      <div className="wrap flex flex-col gap-8 md:flex-row md:justify-between">
        <p className="max-w-sm text-sm text-muted-foreground">Built by David Sak (<a className="tap underline" href={SITE_LINKS.founderX}>@Dejvyq</a>, <a className="tap underline" href={SITE_LINKS.founderSite}>dsak.tech</a>). Open governance spine licensed under Apache-2.0.</p>
        <div className="grid grid-cols-2 gap-x-6 text-sm sm:flex sm:flex-wrap sm:gap-y-3">{links.map(([l, h]) => <a key={l} href={h} target="_blank" rel="noreferrer" className="hover:text-primary max-sm:flex max-sm:min-h-11 max-sm:items-center max-sm:border-b max-sm:border-border">{l}</a>)}</div>
      </div>
      <div ref={word} className="mt-10 flex justify-center overflow-hidden text-[27vw] font-bold leading-[0.8] tracking-[-0.07em]" aria-hidden="true">
        {LETTERS.map((c, k) => <Letter key={k} c={c} k={k} progress={progress} />)}
      </div>
    </footer>
  );
}
