import { useEffect, useState } from "react";
import { MotionConfig, motion, useReducedMotion } from "motion/react";
import Lenis from "lenis";
import Marquee from "react-fast-marquee";
import { Toaster } from "sonner";
import { ArrowRight, GithubLogo } from "@phosphor-icons/react";
import { CLOSING_CTA_COPY, HERO_COPY, SITE_LINKS } from "./content/landingContent";
import { GateField, Reveal } from "./components/fx";
import { Backdrop } from "./components/Backdrop";
import { Facts } from "./components/Facts";
import { Console } from "./components/Console";
import { GateArt } from "./components/GateArt";
import { Learning } from "./components/Learning";
import { Product } from "./components/Product";
import { Classes, Pipeline } from "./components/Story";
import { Compare, Terminal } from "./components/Proof";
import { Audience, Faq, Install, Spine, Surfaces } from "./components/Rest";
import { Footer, jump, Nav } from "./components/Chrome";


const TICKER = [
  ["ALLOW", "docs.read", "text-good"], ["HOLD", "postgres.row.delete", "text-brand-coral"], ["DENY", "unknown.tool", "text-destructive"],
  ["ALLOW", "s3.object.get", "text-good"], ["HOLD", "s3.object.delete", "text-brand-coral"], ["HOLD", "postgres.execute_write", "text-brand-coral"],
] as const;

export default function App() {
  const [dark, setDark] = useState(true);
  const reduce = useReducedMotion();
  useEffect(() => {
    document.documentElement.classList.toggle("dark", dark);
    // The phone's status bar and toolbar follow the theme.
    document.querySelector('meta[name="theme-color"]')?.setAttribute("content", dark ? "#0b0b0c" : "#f7f7f5");
  }, [dark]);
  useEffect(() => {
    // Touch screens keep their own scrolling.
    if (reduce || matchMedia("(pointer: coarse)").matches) return;
    const lenis = new Lenis({ autoRaf: true, anchors: { offset: -64 } });
    return () => lenis.destroy();
  }, [reduce]);

  return (
    <MotionConfig reducedMotion="user">
      <div className="grain relative min-h-screen bg-background text-foreground">
        <Backdrop dark={dark} />
        <a href="#main" className="sr-only focus:not-sr-only focus:fixed focus:left-3 focus:top-3 focus:z-50 focus:rounded-md focus:bg-primary focus:px-3 focus:py-2 focus:text-primary-foreground">Skip to content</a>
        <Nav dark={dark} toggle={() => setDark((d) => !d)} />
        <main id="main" className="relative z-[1]">
          <section className="relative overflow-hidden">
            <div className="gridlines pointer-events-none absolute inset-0 opacity-50" aria-hidden="true" />
            <div className="wrap relative grid grid-cols-1 items-center gap-10 py-10 sm:gap-12 sm:py-14 lg:min-h-[calc(100dvh-10rem)] lg:grid-cols-[6fr_6fr] xl:grid-cols-[13fr_11fr] lg:py-16">
              <div className="min-w-0">
                <h1 className="display text-[clamp(2.6rem,13.5vw,3.4rem)] sm:text-7xl xl:text-[5.6rem]">
                  {"Decide which AI writes go through.".split(" ").map((word, k) => (
                    <span key={k}>
                      <motion.span className="inline-block" initial={{ opacity: 0, y: "0.5em", filter: "blur(12px)" }} animate={{ opacity: 1, y: 0, filter: "blur(0px)" }} transition={{ delay: 0.08 * k, duration: 0.6, ease: [0.2, 0.7, 0.2, 1] }}>{word}</motion.span>{" "}
                    </span>
                  ))}
                </h1>
                <Reveal delay={0.4}><p className="mt-7 max-w-md text-lg leading-relaxed text-muted-foreground">NOMO checks MCP tool calls before they reach your systems. Risky writes wait for your approval.</p></Reveal>
                <Reveal delay={0.55} className="mt-8 flex flex-col gap-3 sm:mt-9 sm:flex-row sm:flex-wrap sm:items-center">
                  <button type="button" onClick={() => jump("install")} className="btn-solid group inline-flex cursor-pointer items-center justify-center gap-2 whitespace-nowrap rounded-md bg-primary px-6 py-3.5 font-semibold text-primary-foreground">{HERO_COPY.primaryCta}<ArrowRight weight="bold" className="transition-transform group-hover:translate-x-1" /></button>
                  <a href={SITE_LINKS.github} target="_blank" rel="noreferrer" className="lift inline-flex items-center justify-center gap-2 rounded-md border border-border bg-background/70 px-6 py-3.5 font-medium"><GithubLogo size={20} weight="fill" />GitHub</a>
                </Reveal>
              </div>
              <div className="min-w-0"><Console /></div>
            </div>
            <Facts />
          </section>

          <GateArt />

          <Product />
          <Spine />
          <Pipeline />
          <section aria-label="How sample calls move through the gate" className="border-y border-border">
            <div className="relative">
              <GateField className="h-64 w-full text-muted-foreground sm:h-80" />
              <div className="pointer-events-none absolute inset-x-0 top-3 flex justify-between px-4 font-mono text-xs text-muted-foreground"><span className="bg-background px-2">agent</span><span className="bg-background px-2 text-foreground">NOMO</span><span className="bg-background px-2">your systems</span></div>
              <p className="pointer-events-none absolute bottom-2 right-4 bg-background px-2 font-mono text-xs text-muted-foreground sm:text-[10px]">sample traffic</p>
            </div>
            <div className="border-t border-border py-4 font-mono text-sm" aria-hidden="true">
              <Marquee play={!reduce} speed={38} autoFill>
                {TICKER.map(([v, tool, c]) => (
                  <span key={tool} className="mr-10 flex items-center gap-2"><b className={c}>{v}</b><span className="text-muted-foreground">{tool}</span></span>
                ))}
              </Marquee>
            </div>
          </section>

          <Classes />
          <Compare />
          <Terminal />
          <Learning />
          <Surfaces />
          <Audience />
          <Install />
          <Faq />

          <section className="dark relative overflow-hidden border-t border-border bg-[#0b0b0c] text-foreground">
            <picture className="pointer-events-none absolute inset-0">
              <source media="(max-width: 700px)" srcSet="/art/ledger-sm.webp" />
              <img src="/art/ledger.webp" alt="" loading="lazy" className="size-full object-cover object-right max-md:opacity-60" />
            </picture>
            <div className="pointer-events-none absolute inset-0 bg-[linear-gradient(90deg,#0b0b0c_20%,rgba(11,11,12,0.55)_55%,transparent)]" />
            <div className="wrap relative py-24 sm:py-48">
              <Reveal><h2 className="display max-w-xl text-4xl sm:text-7xl">Try to delete 41,883 rows.</h2></Reveal>
              <p className="mt-6 max-w-md text-muted-foreground">{CLOSING_CTA_COPY.subtitle}</p>
              <div className="mt-9"><button type="button" onClick={() => jump("install")} className="btn-solid group inline-flex cursor-pointer items-center justify-center gap-3 rounded-md max-sm:w-full bg-primary px-6 py-3.5 font-semibold text-primary-foreground">{HERO_COPY.primaryCta}<ArrowRight weight="bold" className="transition-transform group-hover:translate-x-1" /></button></div>
            </div>
          </section>
        </main>
        <div className="relative z-[1]"><Footer /></div>
        <Toaster theme={dark ? "dark" : "light"} position="bottom-center" />
      </div>
    </MotionConfig>
  );
}
