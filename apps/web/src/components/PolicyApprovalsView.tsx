import { CheckCircle2, Clock, ShieldAlert, XCircle } from "lucide-react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardFooter, CardHeader, CardTitle } from "@/components/ui/card";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import { POLICY_RULES, type PendingHold } from "@/data/mockData";

export function PolicyApprovalsView({
  holds,
  onResolve,
}: {
  holds: PendingHold[];
  onResolve: (id: string, verdict: "approved" | "denied") => void;
}) {
  const pending = holds.filter((h) => h.status === "pending");

  return (
    <div className="flex flex-col gap-6">
      <div className="flex flex-col gap-3">
        <div className="flex items-center justify-between gap-2">
          <div>
            <h2 className="text-lg font-semibold text-foreground">Pending Approval Holds</h2>
            <p className="text-xs text-muted-foreground">
              Exact operation digest, policy digest, scope, and expiry are rechecked before dispatch.
            </p>
          </div>
          <Badge variant={pending.length > 0 ? "coral" : "good"}>
            {pending.length} pending
          </Badge>
        </div>

        {pending.length === 0 ? (
          <Alert variant="good">
            <CheckCircle2 />
            <div>
              <AlertTitle>Approval queue clear</AlertTitle>
              <AlertDescription>
                All held write calls have been resolved and signed into the ledger.
              </AlertDescription>
            </div>
          </Alert>
        ) : (
          <div className="grid gap-4 lg:grid-cols-2">
            {holds.map((h) => (
              <Card key={h.id} className="flex flex-col justify-between">
                <CardHeader>
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="flex items-center gap-2">
                      <Badge variant={h.rClass === "R3" ? "destructive" : "warning"}>
                        {h.rClass}
                      </Badge>
                      <CardTitle className="font-mono text-sm">{h.tool}</CardTitle>
                    </div>
                    {h.status === "pending" ? (
                      <Badge variant="outline" className="text-muted-foreground">
                        <Clock />
                        Expires {h.expiresIn}
                      </Badge>
                    ) : (
                      <Badge variant={h.status === "approved" ? "good" : "destructive"}>
                        {h.status.toUpperCase()}
                      </Badge>
                    )}
                  </div>
                  <CardDescription className="font-mono text-xs">
                    {h.agent} → {h.target} · {h.blastRadius}
                  </CardDescription>
                </CardHeader>

                <CardContent className="flex flex-col gap-3">
                  <pre className="overflow-x-auto rounded-md border border-border bg-background p-3 font-mono text-xs text-foreground">
                    <code>{h.payload}</code>
                  </pre>

                  <div className="flex items-start gap-2 text-xs text-muted-foreground">
                    <ShieldAlert className="mt-0.5 size-4 shrink-0 text-brand-coral" />
                    <span>{h.reason}</span>
                  </div>

                  <div className="flex flex-col gap-1 rounded-md border border-border bg-secondary/40 p-2.5 font-mono text-[11px] text-muted-foreground">
                    <span className="truncate">opDigest: {h.operationDigest}</span>
                    <span className="truncate">policyDigest: {h.policyDigest}</span>
                    <span className="truncate">scope: {h.scope}</span>
                  </div>
                </CardContent>

                <CardFooter className="justify-end border-t border-border pt-4">
                  {h.status === "pending" ? (
                    <>
                      <Button
                        size="sm"
                        variant="destructive"
                        onClick={() => onResolve(h.id, "denied")}
                      >
                        <XCircle />
                        Deny &amp; Sign
                      </Button>
                      <Button
                        size="sm"
                        variant="good"
                        onClick={() => onResolve(h.id, "approved")}
                      >
                        <CheckCircle2 />
                        Approve Exact Digest
                      </Button>
                    </>
                  ) : (
                    <span className="font-mono text-xs text-muted-foreground">
                      Decision signed &amp; appended to ledger (mock preview)
                    </span>
                  )}
                </CardFooter>
              </Card>
            ))}
          </div>
        )}
      </div>

      {/* Active Policy Table */}
      <Card>
        <CardHeader>
          <CardTitle>Active Policy — policy/default.yaml</CardTitle>
          <CardDescription>
            Policy digest <code className="font-mono text-foreground">sha256:3b19e0f2c4a1...77e2</code> · posture <code className="font-mono text-good">fail-closed</code>
          </CardDescription>
        </CardHeader>
        <CardContent className="p-0">
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Class</TableHead>
                <TableHead>Match</TableHead>
                <TableHead>Threshold</TableHead>
                <TableHead>Verdict</TableHead>
                <TableHead className="hidden md:table-cell">Precondition</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {POLICY_RULES.map((rule) => (
                <TableRow key={rule.id}>
                  <TableCell>
                    <Badge
                      variant={
                        rule.rClass === "R0"
                          ? "good"
                          : rule.rClass === "R1"
                            ? "teal"
                            : rule.rClass === "R2"
                              ? "warning"
                              : "destructive"
                      }
                    >
                      {rule.rClass}
                    </Badge>
                  </TableCell>
                  <TableCell className="font-mono text-xs text-foreground">{rule.match}</TableCell>
                  <TableCell className="font-mono text-xs text-muted-foreground">
                    {rule.threshold}
                  </TableCell>
                  <TableCell>
                    <Badge
                      variant={
                        rule.action === "ALLOW"
                          ? "good"
                          : rule.action === "HOLD"
                            ? "coral"
                            : "destructive"
                      }
                    >
                      {rule.action}
                    </Badge>
                  </TableCell>
                  <TableCell className="hidden md:table-cell text-xs text-muted-foreground">
                    {rule.precondition}
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </CardContent>
      </Card>
    </div>
  );
}
