import { useState } from "react";
import { CheckCircle2, ShieldAlert, XCircle, Lock, Hash } from "lucide-react";
import { cn } from "@/lib/utils";

type ScenarioId = "bulk" | "targeted";

interface Scenario {
  id: ScenarioId;
  label: string;
  tool: string;
  sql: string;
  rows: string;
  rClass: "R1" | "R3";
  rLabel: string;
  reason: string;
  opDigest: string;
  policyDigest: string;
  recommended: "deny" | "approve";
}

const SCENARIOS: Record<ScenarioId, Scenario> = {
  bulk: {
    id: "bulk",
    label: "Call #1 · Bulk draft purge",
    tool: "postgres.execute_write",
    sql: "DELETE FROM orders WHERE status = 'draft';",
    rows: "41,883 rows",
    rClass: "R1",
    rLabel: "Reversible with before-image",
    reason: "Exceeds policy/default.yaml auto-allow threshold (< 100 rows).",
    opDigest: "sha256:9f4c2a81e7b0...41d8",
    policyDigest: "sha256:3b19e0f2c4a1...77e2",
    recommended: "deny",
  },
  targeted: {
    id: "targeted",
    label: "Call #2 · Two order IDs",
    tool: "postgres.execute_write",
    sql: "DELETE FROM orders WHERE id IN (17, 23);",
    rows: "2 rows",
    rClass: "R3",
    rLabel: "Irreversible (fixture precondition)",
    reason: "Marked R3 irreversible — requires explicit operator approval.",
    opDigest: "sha256:6d81b3f9a2c4...09fa",
    policyDigest: "sha256:3b19e0f2c4a1...77e2",
    recommended: "approve",
  },
};

export function HeroDecisionDemo() {
  const [active, setActive] = useState<ScenarioId>("bulk");
  const [decisions, setDecisions] = useState<Record<ScenarioId, "pending" | "approved" | "denied">>({
    bulk: "pending",
    targeted: "pending",
  });

  const s = SCENARIOS[active];
  const state = decisions[active];

  const handleDecision = (verdict: "approved" | "denied") => {
    setDecisions((prev) => ({ ...prev, [active]: verdict }));
  };

  return (
    <div className="rounded-xl border border-border bg-card overflow-hidden">
      {/* Top chrome */}
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border bg-secondary/60 px-4 py-2.5">
        <div className="flex items-center gap-2 text-xs font-mono text-muted-foreground">
          <Lock className="size-3.5 text-brand-teal" />
          <span>nomo-proxy · fail-closed · stdio</span>
        </div>
        <div className="flex items-center gap-1 rounded-md border border-border bg-background p-0.5">
          {(["bulk", "targeted"] as const).map((id) => (
            <button
              key={id}
              type="button"
              onClick={() => setActive(id)}
              className={cn(
                "rounded px-2.5 py-1 text-xs font-mono transition-colors cursor-pointer",
                active === id
                  ? "bg-foreground text-background font-medium"
                  : "text-muted-foreground hover:text-foreground",
              )}
            >
              {id === "bulk" ? "41,883 rows (R1)" : "2 rows (R3)"}
            </button>
          ))}
        </div>
      </div>

      {/* Body */}
      <div className="flex flex-col gap-4 p-5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <span className="font-mono text-xs font-semibold text-foreground">{s.tool}</span>
            <span
              className={cn(
                "rounded border px-2 py-0.5 font-mono text-xs font-medium",
                s.rClass === "R3"
                  ? "border-destructive/40 bg-destructive/15 text-destructive"
                  : "border-warning/40 bg-warning/15 text-warning",
              )}
            >
              {s.rClass} · {s.rLabel}
            </span>
          </div>
          <span className="font-mono text-xs text-muted-foreground">Blast radius: {s.rows}</span>
        </div>

        <pre className="overflow-x-auto rounded-lg border border-border bg-background p-3.5 font-mono text-xs leading-relaxed text-foreground">
          <code>{s.sql}</code>
        </pre>

        <div className="flex flex-col gap-1.5 rounded-lg border border-border/80 bg-secondary/40 p-3 text-xs">
          <div className="flex items-center gap-2 font-medium text-foreground">
            <ShieldAlert className="size-3.5 text-brand-coral shrink-0" />
            <span>Policy verdict: HOLD — {s.reason}</span>
          </div>
          <div className="flex flex-wrap gap-x-4 gap-y-1 font-mono text-[11px] text-muted-foreground">
            <span>op: {s.opDigest}</span>
            <span>policy: {s.policyDigest}</span>
          </div>
        </div>

        {/* Action / Result bar */}
        <div className="flex flex-wrap items-center justify-between gap-3 pt-1">
          {state === "pending" ? (
            <>
              <span className="text-xs text-muted-foreground">
                Try operator review (exact digest rechecked before dispatch):
              </span>
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  onClick={() => handleDecision("denied")}
                  className="inline-flex items-center gap-1.5 rounded-md border border-destructive/40 bg-destructive/10 px-3 py-1.5 text-xs font-medium text-destructive hover:bg-destructive/20 transition-colors cursor-pointer"
                >
                  <XCircle className="size-3.5" />
                  Deny (d)
                </button>
                <button
                  type="button"
                  onClick={() => handleDecision("approved")}
                  className="inline-flex items-center gap-1.5 rounded-md bg-good px-3 py-1.5 text-xs font-medium text-good-foreground hover:bg-good/90 transition-colors cursor-pointer"
                >
                  <CheckCircle2 className="size-3.5" />
                  Approve (a)
                </button>
              </div>
            </>
          ) : (
            <div className="flex w-full flex-wrap items-center justify-between gap-2 rounded-md border border-border bg-background px-3 py-2 text-xs">
              <div className="flex items-center gap-2 font-mono">
                <Hash className="size-3.5 text-brand-teal shrink-0" />
                <span className={state === "approved" ? "text-good font-medium" : "text-destructive font-medium"}>
                  {state === "approved" ? "SIGNED & DISPATCHED" : "SIGNED & DENIED"}
                </span>
                <span className="text-muted-foreground hidden sm:inline">
                  · Ed25519 ledger seq #{active === "bulk" ? "0142" : "0143"}
                </span>
              </div>
              <button
                type="button"
                onClick={() => setDecisions((p) => ({ ...p, [active]: "pending" }))}
                className="font-mono text-[11px] text-muted-foreground underline underline-offset-4 hover:text-foreground cursor-pointer"
              >
                Reset
              </button>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
