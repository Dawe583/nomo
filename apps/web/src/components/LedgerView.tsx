import { useMemo, useState } from "react";
import { Check, Copy, Hash, Search, ShieldCheck } from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Separator } from "@/components/ui/separator";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import { type LedgerEntry, type RClass, type Verdict } from "@/data/mockData";

function rClassVariant(r: RClass) {
  if (r === "R0") return "good" as const;
  if (r === "R1") return "teal" as const;
  if (r === "R2") return "warning" as const;
  return "destructive" as const;
}

function verdictVariant(v: Verdict) {
  if (v === "ALLOW") return "good" as const;
  if (v === "HOLD") return "coral" as const;
  return "destructive" as const;
}

export function LedgerView({ entries, pendingCount }: { entries: LedgerEntry[]; pendingCount: number }) {
  const [query, setQuery] = useState("");
  const [verdictFilter, setVerdictFilter] = useState<"ALL" | Verdict>("ALL");
  const [selectedId, setSelectedId] = useState<string>(entries[0]?.id ?? "");
  const [copiedVerify, setCopiedVerify] = useState(false);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    return entries.filter((e) => {
      if (verdictFilter !== "ALL" && e.verdict !== verdictFilter) return false;
      if (!q) return true;
      return (
        e.tool.toLowerCase().includes(q) ||
        e.agent.toLowerCase().includes(q) ||
        e.target.toLowerCase().includes(q) ||
        e.rClass.toLowerCase().includes(q) ||
        String(e.seq).includes(q)
      );
    });
  }, [entries, query, verdictFilter]);

  const selected = filtered.find((e) => e.id === selectedId) ?? filtered[0] ?? entries[0];
  const deniedCount = entries.filter((e) => e.verdict === "DENY").length;
  const head = entries[0];

  const verifyCmd =
    'node packages/verifier/verify-ledger.mjs ledger-bundle.jsonl --public-key "$PUBLIC_KEY_SPKI"';

  const copyVerify = async () => {
    try {
      await navigator.clipboard.writeText(verifyCmd);
      setCopiedVerify(true);
      setTimeout(() => setCopiedVerify(false), 1600);
    } catch {
      setCopiedVerify(false);
    }
  };

  return (
    <div className="flex flex-col gap-6">
      {/* KPI row */}
      <div className="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
        <Card>
          <CardHeader className="pb-2">
            <CardDescription>Signed Ledger Entries</CardDescription>
            <CardTitle className="font-mono text-2xl">{entries.length}</CardTitle>
          </CardHeader>
          <CardContent className="text-xs text-muted-foreground">
            Append-only SHA-256 + Ed25519 chain
          </CardContent>
        </Card>
        <Card>
          <CardHeader className="pb-2">
            <CardDescription>Pending Approval Holds</CardDescription>
            <CardTitle className="font-mono text-2xl text-brand-coral">{pendingCount}</CardTitle>
          </CardHeader>
          <CardContent className="text-xs text-muted-foreground">
            Rechecked on release against exact digest
          </CardContent>
        </Card>
        <Card>
          <CardHeader className="pb-2">
            <CardDescription>Fail-Closed Denials</CardDescription>
            <CardTitle className="font-mono text-2xl text-destructive">{deniedCount}</CardTitle>
          </CardHeader>
          <CardContent className="text-xs text-muted-foreground">
            Blocked before reaching upstream MCP
          </CardContent>
        </Card>
        <Card>
          <CardHeader className="pb-2">
            <CardDescription>Chain Head (#{head?.seq})</CardDescription>
            <CardTitle className="font-mono text-sm truncate text-good flex items-center gap-1.5">
              <ShieldCheck className="size-4 shrink-0" />
              {head?.bodyDigest}
            </CardTitle>
          </CardHeader>
          <CardContent className="text-xs text-muted-foreground">
            Ed25519 signature intact
          </CardContent>
        </Card>
      </div>

      {/* Main Ledger + Inspector */}
      <div className="grid gap-6 xl:grid-cols-12">
        <Card className="xl:col-span-8">
          <CardHeader className="gap-4">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div>
                <CardTitle>Ed25519 Hash-Chained Ledger</CardTitle>
                <CardDescription>
                  Every MCP write decision recorded before dispatch. Click any row to inspect digests.
                </CardDescription>
              </div>
              <div className="flex items-center gap-1.5">
                {(["ALL", "ALLOW", "HOLD", "DENY"] as const).map((v) => (
                  <Button
                    key={v}
                    size="sm"
                    variant={verdictFilter === v ? "default" : "outline"}
                    onClick={() => setVerdictFilter(v)}
                    className="font-mono text-xs"
                  >
                    {v}
                  </Button>
                ))}
              </div>
            </div>
            <div className="relative">
              <Search className="pointer-events-none absolute top-2.5 left-3 size-4 text-muted-foreground" />
              <Input
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder="Filter by tool, agent, target, R-class, or seq..."
                className="pl-9"
              />
            </div>
          </CardHeader>
          <CardContent className="p-0">
            <Table>
              <TableHeader>
                <TableRow>
                  <TableHead>Seq</TableHead>
                  <TableHead>Tool &amp; Target</TableHead>
                  <TableHead>Class</TableHead>
                  <TableHead>Verdict</TableHead>
                  <TableHead className="hidden md:table-cell">Blast Radius</TableHead>
                  <TableHead className="hidden sm:table-cell">Time</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {filtered.map((entry) => (
                  <TableRow
                    key={entry.id}
                    data-state={selected?.id === entry.id ? "selected" : undefined}
                    onClick={() => setSelectedId(entry.id)}
                    className="cursor-pointer"
                  >
                    <TableCell className="font-mono text-xs text-muted-foreground">
                      #{entry.seq}
                    </TableCell>
                    <TableCell>
                      <div className="flex flex-col gap-0.5">
                        <span className="font-mono text-xs font-medium text-foreground">
                          {entry.tool}
                        </span>
                        <span className="font-mono text-[11px] text-muted-foreground truncate max-w-[230px]">
                          {entry.target}
                        </span>
                      </div>
                    </TableCell>
                    <TableCell>
                      <Badge variant={rClassVariant(entry.rClass)}>{entry.rClass}</Badge>
                    </TableCell>
                    <TableCell>
                      <Badge variant={verdictVariant(entry.verdict)}>{entry.verdict}</Badge>
                    </TableCell>
                    <TableCell className="hidden md:table-cell font-mono text-xs text-muted-foreground">
                      {entry.blastRadius}
                    </TableCell>
                    <TableCell className="hidden sm:table-cell font-mono text-[11px] text-muted-foreground">
                      {entry.timestamp.replace("2026-12-30 ", "")}
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </CardContent>
        </Card>

        {/* Entry Inspector */}
        {selected && (
          <Card className="xl:col-span-4 flex flex-col">
            <CardHeader>
              <div className="flex items-center justify-between gap-2">
                <CardTitle className="font-mono text-sm">Entry #{selected.seq}</CardTitle>
                <Badge variant={verdictVariant(selected.verdict)}>{selected.verdict}</Badge>
              </div>
              <CardDescription className="font-mono text-xs">{selected.agent}</CardDescription>
            </CardHeader>
            <CardContent className="flex flex-col gap-4 text-xs">
              <p className="text-muted-foreground leading-relaxed">{selected.note}</p>

              <Separator />

              <div className="flex flex-col gap-2 font-mono text-[11px]">
                <div className="flex justify-between gap-2">
                  <span className="text-muted-foreground">prevHash</span>
                  <span className="truncate text-foreground">{selected.prevHash}</span>
                </div>
                <div className="flex justify-between gap-2">
                  <span className="text-muted-foreground">bodyDigest</span>
                  <span className="truncate text-brand-teal">{selected.bodyDigest}</span>
                </div>
                <div className="flex justify-between gap-2">
                  <span className="text-muted-foreground">policyDigest</span>
                  <span className="truncate text-foreground">{selected.policyDigest}</span>
                </div>
                <div className="flex justify-between gap-2">
                  <span className="text-muted-foreground">ed25519Sig</span>
                  <span className="truncate text-good">{selected.ed25519Sig}</span>
                </div>
              </div>

              <div className="flex flex-col gap-1.5">
                <span className="font-mono text-[11px] uppercase text-muted-foreground">
                  Tool arguments
                </span>
                <pre className="overflow-x-auto rounded-md border border-border bg-background p-3 font-mono text-[11px] leading-relaxed text-foreground">
                  <code>{JSON.stringify(selected.args, null, 2)}</code>
                </pre>
              </div>

              <div className="flex flex-col gap-2 rounded-lg border border-border bg-secondary/50 p-3">
                <div className="flex items-center justify-between">
                  <span className="inline-flex items-center gap-1.5 font-mono text-[11px] font-medium text-foreground">
                    <Hash className="size-3.5 text-brand-teal" />
                    Offline verification
                  </span>
                  <Button size="sm" variant="ghost" onClick={copyVerify} className="h-6 px-2 text-[11px]">
                    {copiedVerify ? <Check className="size-3 text-good" /> : <Copy className="size-3" />}
                    {copiedVerify ? "Copied" : "Copy"}
                  </Button>
                </div>
                <code className="break-all font-mono text-[10px] text-muted-foreground">
                  {verifyCmd}
                </code>
              </div>
            </CardContent>
          </Card>
        )}
      </div>
    </div>
  );
}
