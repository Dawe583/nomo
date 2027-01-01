import { useEffect, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import NumberFlow from "@number-flow/react";
import { ArrowCounterClockwise } from "@phosphor-icons/react";
import { Code, Window } from "./Frame";

const CALLS = [
  { id: "bulk", tool: "postgres.row.delete", cls: "R1", sql: "DELETE FROM orders\nWHERE status = 'draft';", rows: 41883, lit: 96, rule: "Above the 100 row auto-allow limit", undo: "Before-image captured first" },
  { id: "two", tool: "postgres.row.delete", cls: "R3", sql: "DELETE FROM orders\nWHERE id IN (17, 23);", rows: 2, lit: 2, rule: "R3 calls always wait for a person", undo: "Irreversible in this fixture" },
  { id: "unknown", tool: "unknown.tool", cls: "??", sql: "// no adapter describes this call", rows: 0, lit: 0, rule: "Unclassified calls are denied", undo: "Fail-closed by default" },
] as const;
type Verdict = "approved" | "denied";

export function Console() {
  const [i, setI] = useState(0);
  const [verdict, setVerdict] = useState<Record<string, Verdict | undefined>>({});
  const [secs, setSecs] = useState(0);
  const c = CALLS[i];
  const auto = c.id === "unknown";
  const v: Verdict | undefined = auto ? "denied" : verdict[c.id];
  useEffect(() => {
    setSecs(0);
    const t = setInterval(() => setSecs((s) => s + 1), 1000);
    return () => clearInterval(t);
  }, [i]);
  const decide = (d: Verdict | undefined) => !auto && setVerdict((s) => ({ ...s, [c.id]: d }));
  const state = auto ? "DENY" : v ? (v === "approved" ? "SENT" : "DENY") : "HOLD";
  const color = (s: string) => (s === "HOLD" ? "text-[#ff705e]" : s === "SENT" ? "text-[#4cc38a]" : "text-[#ff6369]");

  return (
    <motion.div initial={{ opacity: 0, y: 36 }} animate={{ opacity: 1, y: 0 }} transition={{ delay: 0.35, type: "spring", stiffness: 90, damping: 18 }}
      className="console relative" onKeyDown={(e) => { if (e.key === "y") decide("approved"); if (e.key === "n") decide("denied"); }}>
      <Window title="nomo gate / workspace dev" meta={<span className={color(state)}>{state === "HOLD" ? `waiting ${String(Math.floor(secs / 60)).padStart(2, "0")}:${String(secs % 60).padStart(2, "0")}` : "resolved"}</span>}
        status={<><span>Interactive illustration, sample values</span><span className="max-sm:hidden">Nothing is executed</span></>}>
        <div role="tablist" aria-label="Sample calls" className="border-b border-white/10">
          {CALLS.map((x, k) => {
            const s = x.id === "unknown" ? "DENY" : verdict[x.id] ? (verdict[x.id] === "approved" ? "SENT" : "DENY") : "HOLD";
            return (
              <button key={x.id} role="tab" aria-selected={k === i} type="button" onClick={() => setI(k)}
                className={`relative grid w-full cursor-pointer grid-cols-[3rem_1fr_auto_1.75rem] items-center gap-2 px-4 max-[359px]:grid-cols-[2.5rem_1fr_auto] max-[359px]:px-3 max-[359px]:text-[11px] py-3.5 text-left font-mono text-xs sm:py-2.5 ${k === i ? "bg-white/[0.06] text-white" : "text-neutral-500 hover:bg-white/[0.03]"}`}>
                {k === i && <motion.span layoutId="row" className="absolute inset-y-0 left-0 w-0.5 bg-[#ff705e]" />}
                <b className={color(s)}>{s}</b>
                <span className="truncate">{x.tool}</span>
                <span className="tabular-nums">{x.rows ? `${x.rows.toLocaleString("en-US")} rows` : "no adapter"}</span>
                <span className="text-right text-neutral-400 max-[359px]:hidden">{x.cls}</span>
              </button>
            );
          })}
        </div>
        <Code code={c.sql} />
        <div className="border-t border-white/10 px-4 py-4">
          <div className="flex items-end justify-between gap-3 font-mono text-xs text-neutral-500">
            <span>blast radius</span>
            <span className="text-3xl font-medium tracking-tight text-white sm:text-4xl"><NumberFlow value={c.rows} /><span className="ml-2 text-xs text-neutral-500">rows</span></span>
          </div>
          <div className="mt-3 grid grid-cols-[repeat(32,1fr)] gap-[2px]" aria-hidden="true">
            {Array.from({ length: 96 }, (_, k) => (
              <motion.i key={`${c.id}-${v}-${k}`} className="aspect-square" initial={{ opacity: 0.2 }} animate={{ opacity: 1 }} transition={{ delay: k * 0.006 }}
                style={{ background: k < c.lit ? (v === "approved" ? "#4cc38a" : v === "denied" ? "#3a3d42" : "#ff705e") : "#1d2024" }} />
            ))}
          </div>
          <dl className="mt-4 grid gap-1 font-mono text-xs">
            <div className="flex gap-3"><dt className="w-10 shrink-0 text-neutral-600">rule</dt><dd>{c.rule}</dd></div>
            <div className="flex gap-3"><dt className="w-10 shrink-0 text-neutral-600">undo</dt><dd>{c.undo}</dd></div>
          </dl>
        </div>
        <div className="min-h-[5.5rem] border-t border-white/10 p-3">
          <AnimatePresence mode="wait" initial={false}>
            {v ? (
              <motion.div key={`${c.id}-done`} initial={{ opacity: 0, y: 8 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0 }} className="flex items-center justify-between gap-3 px-1 font-mono text-xs leading-6">
                <div aria-live="polite">
                  <p className="text-neutral-500">ledger #1 <span className="text-neutral-200">{auto ? "denied" : "held"}</span> <span className="text-[#4cc3d9]">signed</span></p>
                  {!auto && <motion.p initial={{ opacity: 0 }} animate={{ opacity: 1 }} transition={{ delay: 0.35 }} className="text-neutral-500">ledger #2 <span className={v === "approved" ? "text-[#4cc38a]" : "text-[#ff6369]"}>{v === "approved" ? "approved, forwarded" : "cancelled by you"}</span> <span className="text-[#4cc3d9]">signed</span></motion.p>}
                </div>
                {!auto && <button type="button" onClick={() => decide(undefined)} className="flex min-h-11 cursor-pointer items-center gap-2 rounded border border-white/15 px-3 py-2 text-neutral-300 hover:border-white/50"><ArrowCounterClockwise size={14} />Reset</button>}
              </motion.div>
            ) : (
              <motion.div key={`${c.id}-ask`} initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} className="grid grid-cols-2 gap-2">
                <button type="button" onClick={() => decide("denied")} className="key flex h-14 cursor-pointer items-center justify-between rounded-md border border-white/15 px-4 text-sm font-medium hover:border-[#ff6369] hover:text-[#ff6369]">Deny<kbd>N</kbd></button>
                <button type="button" onClick={() => decide("approved")} className="key flex h-14 cursor-pointer items-center justify-between rounded-md bg-neutral-100 px-4 text-sm font-semibold text-neutral-950 hover:bg-white">Approve<kbd>Y</kbd></button>
              </motion.div>
            )}
          </AnimatePresence>
        </div>
      </Window>
    </motion.div>
  );
}
