import { useEffect, useRef, type ReactNode } from "react";
import { motion, useReducedMotion } from "motion/react";

export function Reveal({ children, delay = 0, className }: { children: ReactNode; delay?: number; className?: string }) {
  return (
    <motion.div
      className={className}
      initial={{ opacity: 0, y: 28, filter: "blur(8px)" }}
      whileInView={{ opacity: 1, y: 0, filter: "blur(0px)" }}
      viewport={{ once: true, margin: "-60px" }}
      transition={{ duration: 0.7, delay, ease: [0.2, 0.7, 0.2, 1] }}
    >
      {children}
    </motion.div>
  );
}

/** Sample traffic flowing through the gate: allowed calls pass, held calls wait, denied calls bounce. */
export function GateField({ className }: { className?: string }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const reduce = useReducedMotion();
  useEffect(() => {
    const c = ref.current!;
    const ctx = c.getContext("2d")!;
    let w = 0, h = 0, raf = 0, visible = true;
    type P = { x: number; lane: number; v: number; kind: 0 | 1 | 2; wait: number; back: boolean };
    const lanes = 7;
    const make = (x: number, lane: number): P => {
      const r = Math.random();
      return { x, lane, v: 0.0016 + Math.random() * 0.0018, kind: r < 0.64 ? 0 : r < 0.86 ? 1 : 2, wait: 0, back: false };
    };
    const ps: P[] = Array.from({ length: 34 }, (_, i) => make(Math.random() * 1.1 - 0.1, i % lanes));
    const colors = ["#30b45a", "#ff705e", "#e5484d"];
    const size = () => {
      const d = Math.min(devicePixelRatio, 2);
      w = c.clientWidth; h = c.clientHeight;
      c.width = w * d; c.height = h * d; ctx.setTransform(d, 0, 0, d, 0, 0);
    };
    const draw = () => {
      ctx.clearRect(0, 0, w, h);
      const gx = w / 2;
      const muted = getComputedStyle(c).color;
      ctx.strokeStyle = muted;
      for (let l = 0; l < lanes; l++) {
        const y = ((l + 0.5) / lanes) * h;
        ctx.globalAlpha = 0.16;
        ctx.beginPath(); ctx.moveTo(0, y); ctx.lineTo(w, y); ctx.stroke();
      }
      ctx.globalAlpha = 1;
      for (let i = 0; i < 24; i++) {
        ctx.fillStyle = i === 7 ? "#ff705e" : i === 16 ? "#00a9bd" : muted;
        ctx.fillRect(gx - 5, (i / 24) * h + 2, 10, h / 24 - 4);
      }
      for (const p of ps) {
        const y = ((p.lane + 0.5) / lanes) * h;
        const x = p.x * w;
        const before = x < gx - 14;
        ctx.fillStyle = before && !p.back ? muted : colors[p.kind];
        ctx.fillRect(x - 5, y - 5, 10, 10);
        if (p.wait > 0) {
          ctx.strokeStyle = colors[1];
          ctx.globalAlpha = 0.5 + 0.5 * Math.sin(p.wait / 6);
          ctx.strokeRect(x - 10, y - 10, 20, 20);
          ctx.globalAlpha = 1;
        }
        for (let t = 1; t < 5; t++) {
          ctx.globalAlpha = 0.22 - t * 0.04;
          ctx.fillRect(x - 5 - (p.back ? -1 : 1) * t * 12, y - 2, 8, 4);
        }
        ctx.globalAlpha = 1;
      }
    };
    const step = () => {
      const stop = 0.5 - 18 / w;
      for (let i = 0; i < ps.length; i++) {
        const p = ps[i];
        if (p.wait > 0) {
          p.wait--;
          if (p.wait === 0) p.x = 0.5 + 18 / w;
        } else if (p.back) p.x -= p.v * 1.4;
        else {
          const nx = p.x + p.v;
          if (p.x < stop && nx >= stop) {
            if (p.kind === 1) { p.wait = 110; p.x = stop; continue; }
            if (p.kind === 2) { p.back = true; continue; }
          }
          p.x = nx;
        }
        if (p.x > 1.08 || p.x < -0.12) ps[i] = make(-0.08, p.lane);
      }
      draw();
      if (visible) raf = requestAnimationFrame(step);
    };
    size();
    const ro = new ResizeObserver(() => { size(); draw(); });
    ro.observe(c);
    const io = new IntersectionObserver(([e]) => {
      visible = e.isIntersecting;
      cancelAnimationFrame(raf);
      if (visible && !reduce) raf = requestAnimationFrame(step);
    });
    io.observe(c);
    draw();
    return () => { cancelAnimationFrame(raf); ro.disconnect(); io.disconnect(); };
  }, [reduce]);
  return <canvas ref={ref} className={className} aria-hidden="true" />;
}
