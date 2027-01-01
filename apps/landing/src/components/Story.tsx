import { useRef, useState } from "react";
import { AnimatePresence, motion, useInView, useMotionValueEvent, useScroll } from "motion/react";
import { ArrowUUpLeft, Check, CheckCircle, Funnel, PaperPlaneTilt, Path, Pause, Prohibit, Signature, Warning } from "@phosphor-icons/react";
import { PIPELINE_COPY, R_CLASSES_COPY } from "@/content/landingContent";
import { Heading } from "./Heading";
import { Code, Window } from "./Frame";

function StageVisual({ i }: { i: number }) {
  if (i === 0)
    return (
      <div className="grid w-full max-w-sm gap-3">
        {[
          { t: "Allow", I: Check, c: "text-good" },
          { t: "Hold", I: Pause, c: "text-brand-coral" },
          { t: "Deny", I: Prohibit, c: "text-destructive" },
        ].map(({ t, I, c }, k) => (
          <motion.div key={t} initial={{ x: -60, opacity: 0 }} animate={{ x: k === 1 ? 28 : 0, opacity: 1 }} transition={{ delay: k * 0.14, type: "spring", stiffness: 140, damping: 16 }} className={`flex items-center gap-4 rounded-lg border border-border bg-card p-5 ${c}`}>
            <I size={30} weight="fill" />
            <span className="text-3xl font-semibold tracking-tight">{t}</span>
          </motion.div>
        ))}
      </div>
    );
  if (i === 1)
    return (
      <div className="flex w-full max-w-sm flex-col items-center">
        {["#0141", "#0142", "#0143"].map((s, k) => (
          <div key={s} className="flex w-full flex-col items-center">
            {k > 0 && <motion.span initial={{ scaleY: 0 }} animate={{ scaleY: 1 }} transition={{ delay: k * 0.35 }} className="h-8 w-px origin-top bg-brand-teal" />}
            <motion.div initial={{ opacity: 0, scale: 0.85 }} animate={{ opacity: 1, scale: 1 }} transition={{ delay: k * 0.35 }} className="flex w-full items-center justify-between rounded-lg border border-border bg-card p-4 font-mono text-sm">
              <span>entry {s}</span>
              <span className="flex items-center gap-2 text-brand-teal"><Signature size={20} weight="duotone" />Ed25519</span>
            </motion.div>
          </div>
        ))}
        <p className="mt-4 font-mono text-xs text-muted-foreground">sample sequence numbers</p>
      </div>
    );
  return (
    <div className="w-full max-w-sm">
      <div className="grid grid-cols-12 gap-1.5">
        {Array.from({ length: 96 }, (_, k) => {
          const hit = k % 7 === 2;
          return (
            <motion.span key={k} className="aspect-square rounded-[3px]"
              initial={{ backgroundColor: "var(--border)" }}
              animate={hit ? { backgroundColor: ["var(--border)", "#e5484d", "#e5484d", "#30b45a"], scale: [1, 0.55, 0.55, 1] } : { backgroundColor: "var(--border)" }}
              transition={hit ? { duration: 3.2, repeat: Infinity, repeatDelay: 0.8, delay: (k % 12) * 0.05 } : undefined} />
          );
        })}
      </div>
      <p className="mt-4 flex items-center gap-2 font-mono text-xs text-muted-foreground"><ArrowUUpLeft size={16} weight="bold" />only the captured rows are restored</p>
    </div>
  );
}

export function Pipeline() {
  const ref = useRef<HTMLDivElement>(null);
  const [active, setActive] = useState(0);
  const { scrollYProgress } = useScroll({ target: ref, offset: ["start start", "end end"] });
  useMotionValueEvent(scrollYProgress, "change", (v) => setActive(Math.min(2, Math.max(0, Math.floor(v * 3)))));
  return (
    <section id="how" className="border-t border-border">
      <div className="wrap pt-16 sm:pt-32">
        <Heading icon={Path} label="Pipeline" title="Every write makes three stops." sub={PIPELINE_COPY.subtitle} />
      </div>
      <div ref={ref} className="relative hidden h-[240vh] lg:block">
        <div className="wrap sticky top-16 grid h-[calc(100dvh-4rem)] grid-cols-2 items-center gap-16">
          <ol className="relative grid gap-10 pl-8">
            <span className="absolute inset-y-1 left-0 w-px bg-border" />
            <motion.span className="absolute inset-y-1 left-0 w-px origin-top bg-primary" style={{ scaleY: scrollYProgress }} />
            {PIPELINE_COPY.stages.map((s, k) => (
              <motion.li key={s.step} animate={{ opacity: k === active ? 1 : 0.28, x: k === active ? 8 : 0 }}>
                <h3 className="flex items-center gap-3 text-3xl font-semibold tracking-tight"><StageIcon k={k} />{s.title}</h3>
                <p className="mt-3 max-w-md leading-relaxed text-muted-foreground">{s.desc}</p>
                <p className="mt-3 font-mono text-xs text-brand-teal">{s.meta}</p>
              </motion.li>
            ))}
          </ol>
          <div className="flex min-h-96 items-center justify-center">
            <AnimatePresence mode="wait">
              <motion.div key={active} className="flex w-full justify-center" initial={{ opacity: 0, y: 30 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: -30 }} transition={{ duration: 0.25 }}>
                <StageVisual i={active} />
              </motion.div>
            </AnimatePresence>
          </div>
        </div>
      </div>
      <div className="wrap grid gap-16 py-16 lg:hidden">
        {PIPELINE_COPY.stages.map((s, k) => <MobileStage key={s.step} k={k} />)}
      </div>
    </section>
  );
}

function MobileStage({ k }: { k: number }) {
  const ref = useRef<HTMLDivElement>(null);
  const seen = useInView(ref, { once: true, margin: "-80px" });
  const s = PIPELINE_COPY.stages[k];
  return (
    <div ref={ref}>
      <h3 className="flex items-center gap-3 text-2xl font-semibold tracking-tight"><StageIcon k={k} />{s.title}</h3>
      <p className="mt-2 text-sm leading-relaxed text-muted-foreground">{s.desc}</p>
      <div className="mt-6 flex min-h-64 items-center justify-center overflow-hidden pr-7">{seen && <StageVisual i={k} />}</div>
    </div>
  );
}

const CLASS_ICONS = [CheckCircle, ArrowUUpLeft, Warning, Prohibit];
// Lines copied from policy/default.yaml in the repository; other rules omitted.
const POLICY = `rules:
  - match: { class: r0 }
    decision: allow
  - match: { class: r1, blast_radius: { lt: 100 } }
    decision: allow
  - match: { class: [r2, r3] }
    decision: hold
    seconds: 120
    notify: [cli, slack]`;
const STAGE_ICONS = [Funnel, Signature, PaperPlaneTilt];
function StageIcon({ k }: { k: number }) {
  const I = STAGE_ICONS[k];
  return <I size={28} weight="duotone" className="shrink-0 text-primary" />;
}
const TONES = ["#30b45a", "#00a9bd", "#ee985e", "#e5484d"];

export function Classes() {
  const [i, setI] = useState(1);
  const r = R_CLASSES_COPY[i];
  return (
    <section className="border-t border-border py-16 sm:py-32">
      <div className="wrap">
        <Heading icon={ArrowUUpLeft} label="Reversibility" title="How far back can you go?" sub="Each call gets a reversibility class. Pick one to see what the policy does with it." />
        <div className="mt-12 grid grid-cols-4 gap-1.5 sm:gap-3">
          {R_CLASSES_COPY.map((x, k) => (
            <button key={x.code} type="button" onClick={() => setI(k)} aria-pressed={k === i} className="group cursor-pointer text-left">
              <motion.span className="block rounded-md" style={{ backgroundColor: TONES[k] }} animate={{ height: k === i ? 140 : 56 + k * 10, opacity: k === i ? 1 : 0.32 }} whileHover={{ opacity: k === i ? 1 : 0.6 }} transition={{ type: "spring", stiffness: 220, damping: 22 }} />
              <span className={`mt-3 flex items-center gap-2 font-mono text-sm ${k === i ? "text-foreground" : "text-muted-foreground"}`}>
                {(() => { const I = CLASS_ICONS[k]; return <I size={20} weight="duotone" style={{ color: TONES[k] }} />; })()}
                {x.code}
              </span>
            </button>
          ))}
        </div>
        <AnimatePresence mode="wait">
          <motion.div key={r.code} initial={{ opacity: 0, y: 14 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: -14 }} transition={{ duration: 0.2 }} className="mt-10 grid gap-4 border-t border-border pt-8 md:grid-cols-3">
            <h3 className="text-3xl font-semibold tracking-tight" style={{ color: TONES[i] }}>{r.label}</h3>
            <p className="text-muted-foreground">{r.meaning}</p>
            <p className="font-mono text-sm">{r.posture}</p>
          </motion.div>
        </AnimatePresence>
        <Window title="policy/default.yaml (excerpt)" className="mt-10" status={<><span>first matching rule wins</span><span>edit to fit your systems</span></>}>
          <Code code={POLICY} />
        </Window>
        <p className="mt-10 max-w-2xl text-sm leading-relaxed text-muted-foreground">
          <span className="font-mono text-foreground">fail-closed</span> is the default: unknown tools, unclassified calls, invalid policy, ledger failures and internal errors deny.{" "}
          <span className="font-mono text-foreground">observe</span> forwards calls and records decisions where possible, for trials and shadow runs only.
        </p>
      </div>
    </section>
  );
}
