import { useEffect, useRef, useState } from "react";
import { AnimatePresence, motion, useInView, useReducedMotion, useScroll, useTransform } from "motion/react";
import { ArrowsOutSimple, ChatsCircle, HandPalm, LinkSimple, TerminalWindow } from "@phosphor-icons/react";
import { Window } from "./Frame";
import { Heading } from "./Heading";

// Screenshots of the software in the repository. The web UI ones show sample
// data produced by a scripted local stand-in for the model.
const SHOTS = [
  { id: "approvals", label: "Approvals", I: HandPalm, src: "/shots/web-approvals.webp", title: "nomo gui / approvals", phone: "/shots/phone-approvals.webp", phoneAlt: "NOMO web approvals on a phone: two held calls, each with a Review and decide button", alt: "NOMO web interface listing two held Postgres deletes waiting for a decision", note: "Held calls wait here, riskiest first." },
  { id: "ledger", label: "Ledger", I: LinkSimple, src: "/shots/web-ledger.webp", title: "nomo gui / ledger", phone: "/shots/phone-ledger.webp", phoneAlt: "NOMO web ledger on a phone showing a verified signature and integrity proof", alt: "NOMO web ledger showing a verified signature and integrity proof above four signed entries", note: "Every call is a signed entry, and the chain is checked." },
  { id: "chat", label: "Workspace", I: ChatsCircle, src: "/shots/web-home.webp", title: "nomo gui", phone: "/shots/phone-home.webp", phoneAlt: "NOMO web new conversation screen on a phone", alt: "NOMO web interface with a new conversation screen", note: "Start a conversation in the local web interface." },
  { id: "tui", label: "Terminal", I: TerminalWindow, src: "/shots/tui-home.webp", title: "nomo tui", phone: "/shots/phone-tui.webp", phoneAlt: "NOMO terminal client home screen", alt: "NOMO terminal client home screen with quick actions for sessions, tools, approvals, ledger and policy", note: "The same controls, one key away in the Rust terminal client." },
] as const;
const DWELL = 6;

export function Product() {
  const [i, setI] = useState(0);
  const [auto, setAuto] = useState(true);
  const reduce = useReducedMotion();
  const ref = useRef<HTMLDivElement>(null);
  const seen = useInView(ref, { margin: "-20%" });
  const running = auto && seen && !reduce;
  useEffect(() => {
    if (!running) return;
    const t = setTimeout(() => setI((x) => (x + 1) % SHOTS.length), DWELL * 1000);
    return () => clearTimeout(t);
  }, [running, i]);
  const flat = reduce || matchMedia("(max-width: 767px)").matches;
  const { scrollYProgress } = useScroll({ target: ref, offset: ["start end", "center center"] });
  const rotateX = useTransform(scrollYProgress, [0, 1], flat ? [0, 0] : [16, 0]);
  const scale = useTransform(scrollYProgress, [0, 1], flat ? [1, 1] : [0.92, 1]);
  const s = SHOTS[i];
  const swipe = useRef<{ x: number; y: number } | null>(null);
  const swiped = useRef(false);
  const step = (d: number) => { setAuto(false); setI((x) => (x + d + SHOTS.length) % SHOTS.length); };
  return (
    <section id="product" className="border-t border-border py-16 sm:py-32">
      <div className="wrap">
        <Heading icon={TerminalWindow} label="Product" title="This is NOMO running." sub="Screenshots from the public repository. The web views hold sample data from a scripted local stand-in." />
        <div role="tablist" aria-label="Screenshots" className="mt-8 grid grid-cols-2 gap-2 sm:mt-12 md:grid-cols-4">
          {SHOTS.map((x, k) => (
            <button key={x.id} role="tab" aria-selected={k === i} type="button" onClick={() => { setI(k); setAuto(false); }}
              className={`lift relative cursor-pointer overflow-hidden rounded-lg border p-4 text-left ${k === i ? "border-primary/60 bg-card" : "border-border bg-card/50"}`}>
              <span className="flex items-center gap-2.5 whitespace-nowrap font-medium"><x.I size={20} weight="duotone" className={k === i ? "text-primary" : "text-muted-foreground"} />{x.label}</span>
              <span className="mt-2 block text-xs leading-relaxed text-muted-foreground max-md:hidden">{x.note}</span>
              {k === i && running && <motion.span key={i} className="absolute inset-x-0 bottom-0 h-0.5 origin-left bg-primary" initial={{ scaleX: 0 }} animate={{ scaleX: 1 }} transition={{ duration: DWELL, ease: "linear" }} />}
            </button>
          ))}
        </div>
        <div ref={ref} className="relative mt-6 max-md:hidden" style={{ perspective: 1600 }}>
          <div className="screen-glow" aria-hidden="true" />
          <motion.div style={{ rotateX, scale, transformOrigin: "50% 100%" }} className="relative rounded-xl border border-border/80 bg-card/40 p-1.5 backdrop-blur sm:p-2.5">
            <Window title={s.title} status={<><span className="truncate">{s.id === "tui" ? "real terminal output" : "real interface, sample data"}</span><span>local only</span></>}
              meta={<a href={s.src} target="_blank" rel="noreferrer" className="tap flex items-center gap-1.5 whitespace-nowrap hover:text-white"><ArrowsOutSimple size={14} />Full size</a>}>
              <div className="overflow-hidden">
                <div className="relative" style={{ aspectRatio: "1912 / 1000" }}>
                  <AnimatePresence initial={false}>
                    <motion.img key={s.id} src={s.src} alt={s.alt} loading="lazy" initial={{ opacity: 0, scale: 1.035 }} animate={{ opacity: 1, scale: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.6, ease: [0.2, 0.7, 0.2, 1] }} className="absolute inset-0 size-full object-cover object-top" />
                  </AnimatePresence>
                </div>
              </div>
            </Window>
          </motion.div>
        </div>
        <div className="mt-4 md:hidden">
          <a href={s.phone} target="_blank" rel="noreferrer" aria-label={`Open the ${s.label} screenshot full size`}
            className="relative mx-auto block w-full max-w-[20rem] select-none overflow-hidden rounded-[2rem] border border-white/15 bg-[#0c0e10] p-2 shadow-2xl"
            style={{ touchAction: "pan-y pinch-zoom", WebkitTouchCallout: "none" }} draggable={false}
            onPointerDown={(e) => { swipe.current = { x: e.clientX, y: e.clientY }; swiped.current = false; }}
            onPointerUp={(e) => {
              const from = swipe.current;
              if (!from) return;
              const dx = e.clientX - from.x;
              if (Math.abs(dx) > 40 && Math.abs(dx) > Math.abs(e.clientY - from.y)) { swiped.current = true; step(dx < 0 ? 1 : -1); }
            }}
            onClick={(e) => { if (swiped.current) e.preventDefault(); }}>
            <div className={`relative overflow-hidden rounded-[1.5rem] bg-[#0b0b0c] ${s.id === "tui" ? "aspect-[1060/762]" : "aspect-[390/700]"}`}>
              <AnimatePresence initial={false}>
                <motion.img key={s.id} src={s.phone} alt={s.phoneAlt} loading="lazy" draggable={false} initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.4 }} className="absolute inset-0 size-full object-contain" />
              </AnimatePresence>
            </div>
          </a>
          <p className="mt-4 text-center text-sm text-muted-foreground" aria-live="polite">{s.note}</p>
          <p className="mt-1 text-center font-mono text-xs text-muted-foreground">{s.id === "tui" ? "real terminal output" : "real interface, sample data"}. Swipe for more, tap to enlarge.</p>
        </div>
      </div>
    </section>
  );
}
