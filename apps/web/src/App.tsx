import { useEffect, useState } from "react";
import {
  FileKey2,
  FlaskConical,
  History,
  Menu,
  Moon,
  Settings,
  ShieldAlert,
  ShieldCheck,
  Sun,
  X,
} from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Separator } from "@/components/ui/separator";
import { NomoMark } from "@/components/NomoMark";
import { LedgerView } from "@/components/LedgerView";
import { PolicyApprovalsView } from "@/components/PolicyApprovalsView";
import { ReplayView } from "@/components/ReplayView";
import { SettingsView } from "@/components/SettingsView";
import {
  INITIAL_HOLDS,
  INITIAL_LEDGER,
  INITIAL_SNAPSHOTS,
  type LedgerEntry,
  type PendingHold,
  type ReplaySnapshot,
} from "@/data/mockData";
import { cn } from "@/lib/utils";

type NavId = "ledger" | "approvals" | "replay" | "settings";

export default function App() {
  const [nav, setNav] = useState<NavId>("ledger");
  const [dark, setDark] = useState(true);
  const [mobileOpen, setMobileOpen] = useState(false);
  const [posture, setPosture] = useState<"fail-closed" | "observe">("fail-closed");
  const [ledger, setLedger] = useState<LedgerEntry[]>(INITIAL_LEDGER);
  const [holds, setHolds] = useState<PendingHold[]>(INITIAL_HOLDS);
  const [snapshots, setSnapshots] = useState<ReplaySnapshot[]>(INITIAL_SNAPSHOTS);

  useEffect(() => {
    document.documentElement.classList.toggle("dark", dark);
  }, [dark]);

  const pendingCount = holds.filter((h) => h.status === "pending").length;

  const handleResolveHold = (id: string, verdict: "approved" | "denied") => {
    const targetHold = holds.find((h) => h.id === id);
    if (!targetHold || targetHold.status !== "pending") return;

    setHolds((prev) => prev.map((h) => (h.id === id ? { ...h, status: verdict } : h)));

    const nextSeq = (ledger[0]?.seq ?? 148) + 1;
    const newEntry: LedgerEntry = {
      seq: nextSeq,
      id: `ldg_0${nextSeq}`,
      timestamp: "2026-12-30 16:40:00 CET",
      agent: targetHold.agent,
      tool: targetHold.tool,
      target: targetHold.target,
      rClass: targetHold.rClass,
      verdict: verdict === "approved" ? "ALLOW" : "DENY",
      blastRadius: targetHold.blastRadius,
      prevHash: ledger[0]?.bodyDigest ?? "sha256:0000",
      bodyDigest: `sha256:${verdict === "approved" ? "a91f4c2e8b01" : "f40d2a1b9c33"}...e71a`,
      ed25519Sig: `ed25519:${verdict === "approved" ? "c4e2a1" : "d90f12"}...8b44`,
      policyDigest: targetHold.policyDigest,
      args: { payload: targetHold.payload, holdId: targetHold.id },
      note:
        verdict === "approved"
          ? "Operator approved exact operationDigest and policyDigest (mock preview)."
          : "Operator denied held write call (mock preview).",
    };
    setLedger((prev) => [newEntry, ...prev]);
  };

  const handleReplay = (id: string) => {
    const snap = snapshots.find((s) => s.id === id);
    if (!snap || snap.driftStatus !== "clean" || snap.replayed) return;
    setSnapshots((prev) => prev.map((s) => (s.id === id ? { ...s, replayed: true } : s)));
  };

  const NAV_ITEMS: { id: NavId; label: string; icon: typeof FileKey2; badge?: number }[] = [
    { id: "ledger", label: "Signed Ledger", icon: FileKey2 },
    { id: "approvals", label: "Policy & Approvals", icon: ShieldAlert, badge: pendingCount },
    { id: "replay", label: "Guarded Replay", icon: History },
    { id: "settings", label: "Settings", icon: Settings },
  ];

  const pageMeta: Record<NavId, { title: string; subtitle: string }> = {
    ledger: {
      title: "Signed Ledger",
      subtitle: "Inspect SHA-256 hash-chained MCP decisions and Ed25519 signatures.",
    },
    approvals: {
      title: "Policy Decisions & Approvals",
      subtitle: "Review held R1–R3 write calls and active policy/default.yaml thresholds.",
    },
    replay: {
      title: "Guarded Replay",
      subtitle: "Restore captured Postgres & S3 before-images with automatic drift refusal.",
    },
    settings: {
      title: "Control Plane Settings",
      subtitle: "Operating posture, Ed25519 verifier key, and workspace preferences.",
    },
  };

  const SidebarContent = (
    <div className="flex h-full flex-col justify-between p-4">
      <div className="flex flex-col gap-6">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2.5">
            <NomoMark className="size-7" />
            <div className="flex flex-col">
              <span className="font-mono text-sm font-semibold tracking-wider leading-none">
                NOMO
              </span>
              <span className="font-mono text-[10px] text-muted-foreground mt-0.5">
                Control Plane
              </span>
            </div>
          </div>
          <Button
            size="icon"
            variant="ghost"
            className="lg:hidden"
            aria-label="Close navigation"
            onClick={() => setMobileOpen(false)}
          >
            <X />
          </Button>
        </div>

        <nav aria-label="Dashboard navigation" className="flex flex-col gap-1">
          {NAV_ITEMS.map((item) => {
            const Icon = item.icon;
            const active = nav === item.id;
            return (
              <button
                key={item.id}
                type="button"
                onClick={() => {
                  setNav(item.id);
                  setMobileOpen(false);
                }}
                className={cn(
                  "flex items-center justify-between rounded-md px-3 py-2 text-sm font-medium transition-colors cursor-pointer",
                  active
                    ? "bg-secondary text-foreground border border-border"
                    : "text-muted-foreground hover:bg-secondary/60 hover:text-foreground",
                )}
              >
                <span className="flex items-center gap-2.5">
                  <Icon className="size-4" />
                  {item.label}
                </span>
                {item.badge !== undefined && item.badge > 0 && (
                  <Badge variant="coral">{item.badge}</Badge>
                )}
              </button>
            );
          })}
        </nav>
      </div>

      <div className="flex flex-col gap-3">
        <Separator />
        <div className="rounded-lg border border-border bg-secondary/50 p-3 text-xs">
          <div className="flex items-center gap-1.5 font-mono font-medium text-good">
            <ShieldCheck className="size-3.5" />
            <span>Chain Verified</span>
          </div>
          <p className="mt-1 text-[11px] text-muted-foreground">
            {ledger.length} entries · Ed25519 intact · loopback only
          </p>
        </div>
      </div>
    </div>
  );

  return (
    <div className="flex min-h-screen bg-background text-foreground">
      {/* Desktop Sidebar */}
      <aside className="hidden lg:block w-64 shrink-0 border-r border-border bg-card">
        {SidebarContent}
      </aside>

      {/* Mobile Drawer */}
      {mobileOpen && (
        <div className="fixed inset-0 z-50 flex lg:hidden">
          <div className="w-64 border-r border-border bg-card">{SidebarContent}</div>
          <button
            type="button"
            aria-label="Close overlay"
            className="flex-1 bg-background/70 backdrop-blur-xs"
            onClick={() => setMobileOpen(false)}
          />
        </div>
      )}

      {/* Main Column */}
      <div className="flex flex-1 flex-col min-w-0">
        {/* Explicit Mock Data Banner */}
        <div className="flex flex-wrap items-center justify-center gap-2 border-b border-warning/30 bg-warning/10 px-4 py-1.5 text-center font-mono text-[11px] text-warning">
          <FlaskConical className="size-3.5 shrink-0" />
          <span>
            MOCK DATA PREVIEW — All ledger entries, holds, keys, and replay snapshots are local UI fixtures until wired to the NOMO Control Plane API.
          </span>
        </div>

        {/* Top Bar */}
        <header className="sticky top-0 z-30 flex h-14 items-center justify-between gap-3 border-b border-border bg-background/90 px-4 backdrop-blur-md sm:px-6">
          <div className="flex items-center gap-3 min-w-0">
            <Button
              size="icon"
              variant="outline"
              className="lg:hidden shrink-0"
              aria-label="Open navigation"
              onClick={() => setMobileOpen(true)}
            >
              <Menu />
            </Button>
            <div className="truncate">
              <h1 className="text-sm font-semibold text-foreground truncate">
                {pageMeta[nav].title}
              </h1>
            </div>
          </div>

          <div className="flex items-center gap-2 shrink-0">
            <Badge variant={posture === "fail-closed" ? "good" : "warning"}>
              posture: {posture}
            </Badge>
            <Badge variant="outline" className="hidden sm:inline-flex">
              MOCK DATA
            </Badge>
            <Button
              size="icon"
              variant="outline"
              aria-label={dark ? "Switch to light mode" : "Switch to dark mode"}
              onClick={() => setDark((d) => !d)}
            >
              {dark ? <Sun /> : <Moon />}
            </Button>
          </div>
        </header>

        {/* Page Content */}
        <main className="flex-1 p-4 sm:p-6">
          <div className="mx-auto flex max-w-6xl flex-col gap-6">
            <p className="text-sm text-muted-foreground">{pageMeta[nav].subtitle}</p>
            {nav === "ledger" && <LedgerView entries={ledger} pendingCount={pendingCount} />}
            {nav === "approvals" && (
              <PolicyApprovalsView holds={holds} onResolve={handleResolveHold} />
            )}
            {nav === "replay" && <ReplayView snapshots={snapshots} onReplay={handleReplay} />}
            {nav === "settings" && (
              <SettingsView
                posture={posture}
                onPostureChange={setPosture}
                dark={dark}
                onDarkChange={setDark}
              />
            )}
          </div>
        </main>
      </div>
    </div>
  );
}
