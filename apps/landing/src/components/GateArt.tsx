import { useRef } from "react";
import { motion, useReducedMotion, useScroll, useTransform } from "motion/react";
import { Reveal } from "./fx";

const STEPS = [
  { k: "In", t: "Your agent makes a tool call", d: "It reaches NOMO before it reaches anything else." },
  { k: "At the gate", t: "Allow, hold or deny", d: "A risky write stops here and waits for your answer." },
  { k: "Out", t: "Only cleared calls go on", d: "The decision is signed into the ledger." },
];

export function GateArt() {
  const ref = useRef<HTMLElement>(null);
  const reduce = useReducedMotion();
  const { scrollYProgress } = useScroll({ target: ref, offset: ["start end", "end start"] });
  const y = useTransform(scrollYProgress, [0, 1], reduce ? ["0%", "0%"] : ["-7%", "7%"]);
  const scale = useTransform(scrollYProgress, [0, 0.5], reduce ? [1, 1] : [1.14, 1.02]);
  return (
    <section ref={ref} aria-label="One call through the gate" className="dark border-y border-border bg-[#0b0b0c] text-foreground">
      <div className="relative overflow-hidden">
        <motion.picture className="block" style={{ y, scale }}>
          <source media="(max-width: 700px)" srcSet="/art/gate-sm.webp" />
          <img src="/art/gate.webp" width={1916} height={821} loading="lazy" alt="Illustration: streams of light passing through slots in a dark gate, with one orange block stopped in front of it" className="h-[46vw] max-h-[40rem] min-h-64 w-full object-cover" />
        </motion.picture>
        <div className="pointer-events-none absolute inset-0 bg-[linear-gradient(#0b0b0c,transparent_22%,transparent_70%,#0b0b0c)]" />
      </div>
      <ol className="wrap grid gap-px pb-16 md:grid-cols-3">
        {STEPS.map((s, k) => (
          <li key={s.k} className="border-t border-white/15 pt-5 md:pr-10">
            <Reveal delay={k * 0.15}>
              <p className={`font-mono text-xs ${k === 1 ? "text-[#ff705e]" : "text-neutral-500"}`}>{s.k}</p>
              <h3 className="mt-3 text-xl font-semibold tracking-tight">{s.t}</h3>
              <p className="mt-2 pb-6 text-sm leading-relaxed text-muted-foreground">{s.d}</p>
            </Reveal>
          </li>
        ))}
      </ol>
    </section>
  );
}
