import { Badge, useText } from "./ui";
import { providerStatus, runState } from "./workspace-state";
import type { Row } from "./api";

// The runtime words these in English; anything else is shown as it arrives.
const detailsInCzech: Record<string, string> = {
  "Environment provider has not been checked.": "Poskytovatel z prostředí ještě nebyl ověřen.",
  "No provider credential is configured.": "Není nastavený žádný přístup k poskytovateli.",
  "The provider is configured but not usable.": "Poskytovatel je nastavený, ale nelze ho použít.",
  "Provider rate limit reached.": "Byl dosažen limit poskytovatele.",
};
const providerDetail = (detail: string, t: (cs: string, en: string) => string) =>
  t(detailsInCzech[detail] ?? detail, detail);

export function ProviderNotice({
  provider,
  setup,
}: {
  provider?: Row;
  setup?: () => void;
}) {
  const t = useText();
  if (!provider)
    return (
      <p role="status">{t("Ověřuji poskytovatele…", "Checking provider…")}</p>
    );
  const status = providerStatus(provider);
  const labels = {
    ready: t("Připraven", "Ready"),
    "setup-required": t("Vyžaduje nastavení", "Setup required"),
    "rate-limited": t("Limit poskytovatele", "Rate limited"),
    unavailable: t("Nedostupný", "Unavailable"),
  };
  return (
    <div className="provider-state" role="status">
      <Badge value={status}>{labels[status]}</Badge>
      {provider.detail && <p>{providerDetail(provider.detail, t)}</p>}
      {status === "rate-limited" && provider.retryAt && (
        <p>
          {t("Další pokus nejdříve", "Retry no earlier than")}:{" "}
          <time dateTime={provider.retryAt}>
            {new Date(provider.retryAt).toLocaleString()}
          </time>
        </p>
      )}
      {status !== "ready" && setup && (
        <button type="button" onClick={setup}>
          {t("Nastavit poskytovatele", "Set up provider")}
        </button>
      )}
    </div>
  );
}

export function RunStatus({ run }: { run: Row }) {
  const t = useText(),
    state = runState(run);
  const labels = {
    idle: t("Neaktivní", "Idle"),
    running: t("Běží", "Running"),
    "awaiting-approval": t("Čeká na schválení", "Awaiting approval"),
    stopping: t("Zastavuje se", "Stopping"),
    stopped: t("Zastaven", "Stopped"),
    failed: t("Selhal", "Failed"),
    unknown: t("Výsledek neznámý", "Outcome unknown"),
    paused:
      run.status === "queued"
        ? t("Ve frontě", "Queued")
        : t("Pozastaven", "Paused"),
  };
  return <Badge value={state}>{labels[state]}</Badge>;
}
