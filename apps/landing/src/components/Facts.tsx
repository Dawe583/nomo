import { HardDrives, Scales, ShieldCheck, Signature } from "@phosphor-icons/react";
import { motion } from "motion/react";

const FACTS = [
  { I: ShieldCheck, t: "Fail-closed", d: "Unknown tools and errors deny" },
  { I: Signature, t: "Ed25519 ledger", d: "Signed and hash-chained" },
  { I: HardDrives, t: "Runs locally", d: "No account, no cloud needed" },
  { I: Scales, t: "Apache-2.0", d: "Source you can read" },
];

export function Facts() {
  return (
    <div className="wrap relative pb-14">
      <ul className="grid grid-cols-2 gap-px overflow-hidden rounded-lg border border-border bg-border lg:grid-cols-4">
        {FACTS.map((f, k) => (
          <li key={f.t} className="bg-card/90 p-4 sm:p-5">
            <motion.div initial={{ opacity: 0, y: 10 }} animate={{ opacity: 1, y: 0 }} transition={{ delay: 0.5 + k * 0.08 }} className="flex items-start gap-3.5">
              <f.I size={28} weight="duotone" className="shrink-0 text-primary" />
              <span><span className="block text-sm font-semibold sm:text-base">{f.t}</span><span className="mt-0.5 block text-xs text-muted-foreground sm:text-sm">{f.d}</span></span>
            </motion.div>
          </li>
        ))}
      </ul>
    </div>
  );
}
