import { useState } from "react";
import { AlertTriangle, Check, Copy, KeyRound, Shield } from "lucide-react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Separator } from "@/components/ui/separator";
import { Switch } from "@/components/ui/switch";
import { MOCK_PUBLIC_KEY_SPKI } from "@/data/mockData";

export function SettingsView({
  posture,
  onPostureChange,
  dark,
  onDarkChange,
}: {
  posture: "fail-closed" | "observe";
  onPostureChange: (p: "fail-closed" | "observe") => void;
  dark: boolean;
  onDarkChange: (d: boolean) => void;
}) {
  const [copiedKey, setCopiedKey] = useState(false);

  const copyKey = async () => {
    try {
      await navigator.clipboard.writeText(MOCK_PUBLIC_KEY_SPKI);
      setCopiedKey(true);
      setTimeout(() => setCopiedKey(false), 1600);
    } catch {
      setCopiedKey(false);
    }
  };

  return (
    <div className="flex flex-col gap-6 max-w-4xl">
      <Card>
        <CardHeader>
          <CardTitle className="flex items-center gap-2">
            <Shield className="size-4 text-brand-teal" />
            Operating Posture
          </CardTitle>
          <CardDescription>
            Choose how NOMO behaves on unknown tools, invalid policy, or ledger errors.
          </CardDescription>
        </CardHeader>
        <CardContent className="flex flex-col gap-4">
          <div className="flex flex-wrap items-center justify-between gap-4 rounded-lg border border-border bg-secondary/40 p-4">
            <div className="flex flex-col gap-1">
              <div className="flex items-center gap-2">
                <span className="font-mono text-sm font-semibold">fail-closed</span>
                <Badge variant={posture === "fail-closed" ? "good" : "secondary"}>
                  {posture === "fail-closed" ? "ACTIVE" : "RECOMMENDED"}
                </Badge>
              </div>
              <p className="text-xs text-muted-foreground max-w-xl">
                Default production posture. Denies unknown tools, unclassified calls, invalid policies, and ledger write errors.
              </p>
            </div>
            <Switch
              aria-label="Toggle fail-closed posture"
              checked={posture === "fail-closed"}
              onCheckedChange={(checked) => onPostureChange(checked ? "fail-closed" : "observe")}
            />
          </div>

          {posture === "observe" && (
            <Alert variant="warning">
              <AlertTriangle />
              <div>
                <AlertTitle>Observe mode enabled (shadow runs only)</AlertTitle>
                <AlertDescription>
                  Calls are forwarded and non-allow verdicts are logged to stderr. Switch back to fail-closed before connecting production targets.
                </AlertDescription>
              </div>
            </Alert>
          )}
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle className="flex items-center gap-2">
            <KeyRound className="size-4 text-brand-coral" />
            Ed25519 Signing Key &amp; Offline Verifier
          </CardTitle>
          <CardDescription>
            Share this SPKI public key out-of-band with reviewers verifying exported JSONL ledger bundles.
          </CardDescription>
        </CardHeader>
        <CardContent className="flex flex-col gap-4">
          <div className="flex flex-col gap-2">
            <span className="font-mono text-xs text-muted-foreground">PUBLIC_KEY_SPKI (mock fixture)</span>
            <div className="flex items-center gap-2">
              <code className="flex-1 overflow-x-auto rounded-md border border-border bg-background px-3 py-2 font-mono text-xs text-foreground">
                {MOCK_PUBLIC_KEY_SPKI}
              </code>
              <Button size="sm" variant="outline" onClick={copyKey}>
                {copiedKey ? <Check className="text-good" /> : <Copy />}
                {copiedKey ? "Copied" : "Copy"}
              </Button>
            </div>
          </div>

          <Separator />

          <div className="grid gap-3 sm:grid-cols-2 text-xs">
            <div className="rounded-md border border-border bg-secondary/40 p-3">
              <span className="font-mono text-[11px] text-muted-foreground">MCP Proxy Transport</span>
              <p className="mt-1 font-mono text-foreground">stdio (loopback) · 127.0.0.1</p>
            </div>
            <div className="rounded-md border border-border bg-secondary/40 p-3">
              <span className="font-mono text-[11px] text-muted-foreground">Project Workspace Isolation</span>
              <p className="mt-1 font-mono text-good">Loopback-only · normal mode</p>
            </div>
          </div>
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle>Appearance</CardTitle>
          <CardDescription>
            Canonical NOMO tokens from <code className="font-mono">docs/design-tokens.json</code> (WCAG 2.1 AA contrast verified).
          </CardDescription>
        </CardHeader>
        <CardContent className="flex items-center justify-between">
          <div className="flex flex-col gap-0.5">
            <span className="text-sm font-medium text-foreground">Dark appearance</span>
            <span className="text-xs text-muted-foreground">
              Pure black canvas (#000000) with high-contrast labels (#f5f5f7)
            </span>
          </div>
          <Switch aria-label="Toggle dark mode" checked={dark} onCheckedChange={onDarkChange} />
        </CardContent>
      </Card>
    </div>
  );
}
