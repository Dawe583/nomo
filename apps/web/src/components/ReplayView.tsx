import { AlertTriangle, CheckCircle2, Database, HardDrive, RotateCcw } from "lucide-react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardFooter, CardHeader, CardTitle } from "@/components/ui/card";
import { type ReplaySnapshot } from "@/data/mockData";

export function ReplayView({
  snapshots,
  onReplay,
}: {
  snapshots: ReplaySnapshot[];
  onReplay: (id: string) => void;
}) {
  return (
    <div className="flex flex-col gap-6">
      <Alert variant="teal">
        <RotateCcw className="text-brand-teal" />
        <div>
          <AlertTitle>Guarded Replay Vault</AlertTitle>
          <AlertDescription>
            Before-images for Postgres and S3 writes are encrypted at rest. Guarded replay verifies row/object checksums against the signed ledger receipt and refuses to overwrite externally drifted state.
          </AlertDescription>
        </div>
      </Alert>

      <div className="grid gap-4 lg:grid-cols-2">
        {snapshots.map((s) => (
          <Card key={s.id} className="flex flex-col justify-between">
            <CardHeader>
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-2">
                  {s.connector === "postgres" ? (
                    <Database className="size-4 text-brand-teal" />
                  ) : (
                    <HardDrive className="size-4 text-brand-coral" />
                  )}
                  <CardTitle className="font-mono text-sm">{s.id} · Ledger #{s.ledgerSeq}</CardTitle>
                </div>
                {s.replayed ? (
                  <Badge variant="good">REPLAYED</Badge>
                ) : s.driftStatus === "clean" ? (
                  <Badge variant="good">NO DRIFT</Badge>
                ) : (
                  <Badge variant="destructive">DRIFT REFUSED</Badge>
                )}
              </div>
              <CardDescription className="font-mono text-xs">
                {s.target} · {s.capturedAt}
              </CardDescription>
            </CardHeader>

            <CardContent className="flex flex-col gap-3 text-xs">
              <div className="grid gap-2 sm:grid-cols-2">
                <div className="rounded-md border border-border bg-background p-3">
                  <span className="font-mono text-[10px] uppercase text-muted-foreground">
                    Captured before-image
                  </span>
                  <p className="mt-1 font-mono text-[11px] text-good break-words">
                    {s.beforeSummary}
                  </p>
                </div>
                <div className="rounded-md border border-border bg-background p-3">
                  <span className="font-mono text-[10px] uppercase text-muted-foreground">
                    Post-write state
                  </span>
                  <p className="mt-1 font-mono text-[11px] text-foreground break-words">
                    {s.afterSummary}
                  </p>
                </div>
              </div>

              <div className="flex items-start gap-2 rounded-md border border-border bg-secondary/40 p-2.5 text-muted-foreground">
                {s.driftStatus === "clean" ? (
                  <CheckCircle2 className="mt-0.5 size-4 shrink-0 text-good" />
                ) : (
                  <AlertTriangle className="mt-0.5 size-4 shrink-0 text-destructive" />
                )}
                <span>{s.driftDetail}</span>
              </div>

              <span className="font-mono text-[11px] text-muted-foreground truncate">
                consentDigest: {s.consentDigest}
              </span>
            </CardContent>

            <CardFooter className="justify-end border-t border-border pt-4">
              {s.replayed ? (
                <span className="font-mono text-xs text-good">
                  Before-image restored &amp; signed into ledger (mock)
                </span>
              ) : (
                <Button
                  size="sm"
                  variant={s.driftStatus === "clean" ? "default" : "outline"}
                  disabled={s.driftStatus !== "clean"}
                  onClick={() => onReplay(s.id)}
                >
                  <RotateCcw />
                  {s.driftStatus === "clean" ? "Execute Guarded Replay" : "Blocked by Drift Gate"}
                </Button>
              )}
            </CardFooter>
          </Card>
        ))}
      </div>
    </div>
  );
}
