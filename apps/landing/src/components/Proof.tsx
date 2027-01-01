import { Fragment, useEffect, useRef, useState } from "react";
import { AnimatePresence, motion, useInView, useReducedMotion } from "motion/react";
import { ArrowClockwise, CheckCircle, Database, HandPalm, MinusCircle, Robot, Scales } from "@phosphor-icons/react";
import NumberFlow from "@number-flow/react";
import { Heading } from "./Heading";
import { Window } from "./Frame";
import { COMPARISON_COPY } from "@/content/landingContent";

const VIEWS = [
  { key: "nomo", label: "NOMO" },
  { key: "prompts", label: "Prompt rules" },
  { key: "fullRestore", label: "Full restore" },
] as const;

export function Compare() {
  const [v, setV] = useState<(typeof VIEWS)[number]["key"]>("nomo");
  return (
    <section id="compare" className="border-t border-border py-16 sm:py-32">
      <div className="wrap flex flex-col gap-6 lg:grid lg:grid-cols-[2fr_3fr] lg:gap-12">
        <div className="contents lg:sticky lg:top-28 lg:block lg:self-start">
          <Heading icon={Scales} label="Comparison" title="A prompt asks. A gate decides." sub={COMPARISON_COPY.subtitle} />
          <div className="sticky top-[calc(4rem+env(safe-area-inset-top))] z-20 -mx-5 grid grid-cols-3 gap-2 border-b border-border bg-background/95 px-5 py-3 backdrop-blur lg:static lg:mx-0 lg:mt-8 lg:flex lg:flex-wrap lg:border-0 lg:bg-transparent lg:p-0 lg:backdrop-blur-none">
            {VIEWS.map((x) => (
              <button key={x.key} type="button" onClick={() => setV(x.key)} aria-pressed={v === x.key} className="relative min-h-11 cursor-pointer rounded-md border border-border px-2 py-2 text-sm sm:px-4 lg:min-h-0">
                {v === x.key && <motion.span layoutId="cmp" className="absolute inset-0 rounded-md bg-foreground" transition={{ type: "spring", stiffness: 380, damping: 30 }} />}
                <span className={`relative ${v === x.key ? "text-background" : "text-muted-foreground"}`}>{x.label}</span>
              </button>
            ))}
          </div>
        </div>
        <dl className="grid">
          {COMPARISON_COPY.rows.map((row, k) => (
            <div key={row.dimension} className="border-b border-border py-7 first:pt-0">
              <dt className="flex items-center gap-2 font-mono text-xs text-muted-foreground">
                {v === "nomo" ? <CheckCircle size={18} weight="duotone" className="text-good" /> : <MinusCircle size={18} weight="duotone" />}
                {row.dimension}
              </dt>
              <AnimatePresence mode="wait" initial={false}>
                <motion.dd key={v} initial={{ opacity: 0, y: 18, filter: "blur(6px)" }} animate={{ opacity: 1, y: 0, filter: "blur(0px)" }} exit={{ opacity: 0, y: -12 }} transition={{ duration: 0.22, delay: k * 0.05 }}
                  className={`mt-2 text-xl font-medium leading-snug tracking-tight sm:text-3xl ${v === "nomo" ? "text-foreground" : "text-muted-foreground"}`}>
                  {row[v]}
                </motion.dd>
              </AnimatePresence>
            </div>
          ))}
        </dl>
      </div>
    </section>
  );
}

// Trimmed output of `node scripts/src/moment.mjs` from the repository (fixture data, no database).
type Line = { t: string; tag?: "HOLD" | "STOP" | "PASS" | "LOG"; c?: string };
const RUNS: { name: string; lines: Line[] }[] = [
  { name: "postgres delete denied", lines: [
    { t: "postgres.row.delete (r1, 41883 rows)  waiting for approval", tag: "HOLD" },
    { t: "cancelled by cli", tag: "STOP" },
    { t: "orders unchanged: 41883 rows", c: "text-neutral-200" },
    { t: "ledger records: 2", tag: "LOG" },
  ] },
  { name: "postgres delete approved", lines: [
    { t: "postgres.row.delete (r3, 2 rows)  waiting for approval", tag: "HOLD" },
    { t: "approved by cli", tag: "PASS" },
    { t: "forwarded, simulated result: 2 rows deleted", c: "text-neutral-200" },
    { t: "ledger records: 2", tag: "LOG" },
  ] },
];
const TAG = { HOLD: "bg-[#ff705e] text-[#1a0705]", STOP: "bg-[#ff453a] text-black", PASS: "bg-[#30d158] text-black", LOG: "bg-[#4cc3d9] text-black" };
const TOTAL = 10;

export function Terminal() {
  const ref = useRef<HTMLDivElement>(null);
  const seen = useInView(ref, { once: true, margin: "-100px" });
  const reduce = useReducedMotion();
  const [n, setN] = useState(0);
  const [run, setRun] = useState(0);
  useEffect(() => {
    if (!seen) return;
    if (reduce) return setN(TOTAL);
    setN(0);
    const t = setInterval(() => setN((x) => (x >= TOTAL ? x : x + 1)), 520);
    return () => clearInterval(t);
  }, [seen, run, reduce]);
  let step = 1;
  return (
    <section className="border-t border-border py-16 sm:py-32">
      <div className="wrap">
        <Heading icon={Database} label="Simulation" title="Watch a delete get stopped." sub="This is the output of the simulation in the repository, trimmed. Both answers are scripted and no database is connected." />
        <ol className="mt-10 grid grid-cols-[1fr_auto_1fr_auto_1fr] items-center gap-2 sm:gap-4">
          {([[Robot, "Agent", "asks to delete"], [HandPalm, "NOMO", "holds the call"], [Database, "orders", "waits untouched"]] as const).map(([I, t, d], k) => (
            <Fragment key={t}>
              {k > 0 && (
                <li aria-hidden="true" className="relative h-px w-6 bg-border sm:w-16">
                  <motion.i className={`absolute -top-[3px] size-[7px] ${k === 1 ? "bg-primary" : "bg-muted-foreground/40"}`} animate={k === 1 && !reduce ? { left: ["0%", "90%"] } : undefined} transition={{ duration: 1.4, repeat: Infinity, ease: "linear" }} />
                </li>
              )}
              <li className={`flex min-w-0 flex-col items-center gap-2 rounded-lg border bg-card/90 p-3 text-center sm:flex-row sm:gap-4 sm:p-5 sm:text-left ${k === 1 ? "border-primary/60" : "border-border"}`}>
                <I size={30} weight="duotone" className={k === 1 ? "text-primary" : "text-muted-foreground"} />
                <span className="min-w-0"><span className="block text-sm font-semibold">{t}</span><span className="block text-xs text-muted-foreground">{d}</span></span>
              </li>
            </Fragment>
          ))}
        </ol>
        <div ref={ref} className="mt-4">
          <Window title="node scripts/src/moment.mjs"
            meta={<button type="button" onClick={() => setRun((r) => r + 1)} className="tap flex cursor-pointer items-center gap-1.5 hover:text-white"><ArrowClockwise size={14} />Replay</button>}
            status={<><span>fixture data, no database</span><span>{n >= TOTAL ? "done" : "running"}</span></>}>
            <div className="grid md:grid-cols-2">
              {RUNS.map((r, k) => {
                const head = step++;
                const first = step;
                step += r.lines.length;
                const settled = n > first + 1;
                return (
                  <div key={r.name} className={`p-5 md:min-h-[22rem] font-mono text-xs sm:p-6 sm:text-[13px] ${k ? "border-white/10 max-md:border-t md:border-l" : ""}`}>
                    <p className={`text-neutral-500 transition-opacity ${n >= head ? "opacity-100" : "opacity-0"}`}>moment: {r.name}</p>
                    <div className="my-6 flex items-end justify-between gap-3 border-b border-white/10 pb-5">
                      <span className="text-neutral-600">orders</span>
                      <span className={`text-right text-3xl tracking-tight sm:text-4xl ${settled ? (k ? "text-[#4cc38a]" : "text-white") : "text-neutral-600"}`}>
                        <NumberFlow value={k ? (settled ? 2 : 0) : 41883} />
                        <span className="ml-2 text-xs text-neutral-500">{k ? "rows deleted (simulated)" : "rows kept"}</span>
                      </span>
                    </div>
                    <ol className="relative grid gap-4">
                      {r.lines.map((l, j) => (
                        <li key={`${run}-${j}`} className={`flex items-start gap-3 leading-5 transition-all duration-300 ${n >= first + j ? "translate-x-0 opacity-100" : "-translate-x-2 opacity-0"}`}>
                          <span className={`w-11 shrink-0 rounded-sm text-center text-[11px] font-bold sm:text-[10px] leading-5 ${l.tag ? TAG[l.tag] : "text-neutral-600"}`}>{l.tag ?? "\u2192"}</span>
                          <span className={`whitespace-pre-wrap ${l.c ?? "text-neutral-300"}`}>{l.t}</span>
                        </li>
                      ))}
                    </ol>
                  </div>
                );
              })}
            </div>
          </Window>
        </div>
      </div>
    </section>
  );
}
