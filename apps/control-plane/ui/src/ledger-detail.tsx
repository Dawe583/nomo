import { useState, type ReactNode } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { api, type Row } from "./api";
import { Badge, Dialog, ErrorBox, RedactedJson, useText } from "./ui";
import {
  ledgerEvidence,
  shortDigest,
  type EvidenceValue,
} from "./ledger-evidence";

export function LedgerDetail({ row, close }: { row: Row; close: () => void }) {
  const t = useText(),
    client = useQueryClient();
  const [graph, setGraph] = useState<Row>(),
    [preview, setPreview] = useState<Row>();
  const [error, setError] = useState<unknown>(),
    [busy, setBusy] = useState(false),
    [confirmed, setConfirmed] = useState(false),
    [applied, setApplied] = useState(false);
  const workspace =
    row.workspace ??
    new URLSearchParams(location.search).get("workspace") ??
    "";
  const endpoint = `/api/records/${row.seq}/`;
  const scope = "?workspace=" + encodeURIComponent(workspace);
  async function inspect(action: "taint" | "replay") {
    setBusy(true);
    setError(undefined);
    setConfirmed(false);
    try {
      const result = await api(endpoint + action + scope);
      if (action === "taint") setGraph(result);
      else setPreview(result);
    } catch (e) {
      setError(e);
    } finally {
      setBusy(false);
    }
  }
  async function apply() {
    if (!confirmed || !preview?.digest || preview.canApply === false) return;
    setBusy(true);
    setError(undefined);
    try {
      setPreview(
        await api(endpoint + "replay" + scope, "POST", {
          digest: preview.digest,
        }),
      );
      setApplied(true);
      await client.invalidateQueries();
    } catch (e) {
      setError(e);
      setPreview(undefined);
      setConfirmed(false);
    } finally {
      setBusy(false);
    }
  }
  const nodes: Row[] = Array.isArray(graph?.nodes) ? graph.nodes : [];
  const edges: Row[] = Array.isArray(graph?.edges) ? graph.edges : [];
  const label = (digest: string) => {
    const node = nodes.find((n) => n.digest === digest);
    return node ? `#${node.seq} ${node.tool}` : digest;
  };
  return (
    <Dialog title={`#${row.seq} ${row.tool ?? "Ledger"}`} close={close}>
      <Badge value={row.decision} />
      <p>
        <code>{row.digest ?? row.hash}</code>
      </p>
      <LedgerEvidenceSection row={row} />
      <div className="actions">
        <button disabled={busy} onClick={() => inspect("taint")}>
          {t("Zobrazit vazby", "Show dependencies")}
        </button>
        <button disabled={busy || applied} onClick={() => inspect("replay")}>
          {t("Náhled vrácení změny", "Preview inverse")}
        </button>
      </div>
      <ErrorBox error={error} />
      {graph && (
        <section>
          <h3>{t("Zaznamenané vazby", "Recorded dependencies")}</h3>
          <p>
            {t(
              "Vazba na společný zdroj sama o sobě nedokazuje příčinu. Datová vazba vyžaduje zaznamenaný digest výstupu.",
              "A shared resource does not prove causation. Data dependencies require a recorded output digest.",
            )}
          </p>
          <ul>
            {nodes.map((n) => (
              <li key={n.digest}>
                <strong>
                  #{n.seq} {n.tool}
                </strong>{" "}
                · {n.decision} <Badge value={n.klass} />
              </li>
            ))}
          </ul>
          {edges.length ? (
            <ul>
              {edges.map((e, i) => (
                <li key={i}>
                  <strong>{label(e.from)}</strong> /{" "}
                  <strong>{label(e.to)}</strong>
                  <p>
                    {e.kind === "data"
                      ? t("Datová vazba", "Data dependency")
                      : t("Společný zdroj", "Shared resource")}
                    : <code>{e.via}</code>
                  </p>
                </li>
              ))}
            </ul>
          ) : (
            <p>
              {t(
                "V tomto rozsahu nejsou další zaznamenané vazby.",
                "No further recorded dependencies in this scope.",
              )}
            </p>
          )}
          <details>
            <summary>{t("Zdrojová evidence", "Source evidence")}</summary>
            <RedactedJson value={graph} />
          </details>
        </section>
      )}
      {preview && (
        <section>
          <h3>
            {t("Zachycená inverzní operace", "Captured inverse operation")}
          </h3>
          <pre>
            {Array.isArray(preview.lines) ? preview.lines.join("\n\n") : ""}
          </pre>
          {applied ? (
            <p role="status">
              {t(
                "Změna byla vrácena. Evidence zůstává zachovaná.",
                "Change reversed. Evidence remains preserved.",
              )}
            </p>
          ) : preview.canApply === false ? (
            <p>
              {t(
                "Tuto změnu nyní nelze bezpečně vrátit.",
                "This change cannot be safely reversed now.",
              )}
            </p>
          ) : (
            <>
              <label>
                <input
                  type="checkbox"
                  checked={confirmed}
                  onChange={(e) => setConfirmed(e.target.checked)}
                />
                {t(
                  "Zkontroloval jsem náhled a chci provést tuto změnu.",
                  "I reviewed the preview and want to apply this change.",
                )}
              </label>
              <button
                className="primary"
                disabled={busy || !confirmed}
                onClick={apply}
              >
                {t("Potvrdit vrácení změny", "Confirm inverse")}
              </button>
            </>
          )}
        </section>
      )}
      <details>
        <summary>{t("Úplný záznam", "Full record")}</summary>
        <RedactedJson value={row} />
      </details>
    </Dialog>
  );
}

/**
 * Evidence of one record as the feed returned it: class, digests, approval
 * time, policy attribution and the reversal reference. Missing fields read
 * as not recorded; nothing here is recomputed in the browser.
 */
function LedgerEvidenceSection({ row }: { row: Row }) {
  const t = useText();
  const e = ledgerEvidence(row);
  const notRecorded = t("nezaznamenáno", "not recorded");
  const value = (v: EvidenceValue, digest = false) =>
    v.recorded ? (
      digest ? (
        <code title={v.text}>{shortDigest(v.text, 24)}</code>
      ) : (
        v.text
      )
    ) : (
      <span className="muted">{notRecorded}</span>
    );
  const rows: [string, ReactNode][] = [
    [t("Nástroj", "Tool"), value(e.tool)],
    [
      t("Třída", "Class"),
      e.klass.recorded ? <Badge value={e.klass.text} /> : value(e.klass),
    ],
    [t("Rozhodnutí", "Decision"), value(e.decision)],
    [t("Čas", "Time"), value(e.at)],
    [t("Digest argumentů", "Arguments digest"), value(e.argsDigest, true)],
    [
      t("Digest zachyceného stavu", "Capture digest"),
      value(e.captureDigest, true),
    ],
    [t("Digest záznamu", "Record digest"), value(e.digest, true)],
    [t("Předchozí digest", "Previous digest"), value(e.prevDigest, true)],
    [t("Klíč", "Key"), value(e.keyId)],
    [t("Doba schválení", "Approval time"), value(e.approvalTime)],
  ];
  return (
    <section
      className="ledger-evidence"
      aria-labelledby="ledger-evidence-title"
    >
      <h3 id="ledger-evidence-title">
        {t("Evidence záznamu", "Record evidence")}
      </h3>
      <dl className="ledger-verify-scope">
        {rows.map(([label, node]) => (
          <div key={label}>
            <dt>{label}</dt>
            <dd>{node}</dd>
          </div>
        ))}
      </dl>
      <h4>{t("Přiřazení k politice", "Policy attribution")}</h4>
      {e.attributed ? (
        <dl className="ledger-verify-scope">
          <div>
            <dt>{t("Digest politiky", "Policy digest")}</dt>
            <dd>{value(e.policyDigest, true)}</dd>
          </div>
          <div>
            <dt>{t("Pravidlo", "Rule")}</dt>
            <dd>
              {e.ruleIndex.recorded ? (
                <>#{e.ruleIndex.text}</>
              ) : (
                <span className="muted">
                  {t(
                    "rozhodnutí nejmenovalo pravidlo",
                    "the decision named no rule",
                  )}
                </span>
              )}
            </dd>
          </div>
          <div>
            <dt>{t("Zdůvodnění pravidla", "Rule rationale")}</dt>
            <dd>{value(e.ruleRationale)}</dd>
          </div>
          <div>
            <dt>{t("Model", "Model")}</dt>
            <dd>{value(e.modelId)}</dd>
          </div>
          <div>
            <dt>{t("Digest požadavku", "Request digest")}</dt>
            <dd>{value(e.requestDigest, true)}</dd>
          </div>
        </dl>
      ) : (
        <p className="muted" data-attribution="none">
          {notRecorded}{" "}
          {t(
            "(záznam neuvádí žádné přiřazení k politice)",
            "(the record makes no attribution claim)",
          )}
        </p>
      )}
      <h4>{t("Vrácení změny", "Reversal")}</h4>
      {e.reversal ? (
        <p>
          {t(
            "Tento záznam uvádí vrácení záznamu #" + e.reversal.seq + ".",
            "This record claims to invert record #" + e.reversal.seq + ".",
          )}{" "}
          {e.reversal.digest && (
            <code title={e.reversal.digest}>
              {shortDigest(e.reversal.digest, 24)}
            </code>
          )}
        </p>
      ) : (
        <p className="muted">
          {t(
            "Žádný odkaz na vrácený záznam (záznam nic nevrací).",
            "No reversal reference (this record inverts nothing).",
          )}
        </p>
      )}
    </section>
  );
}
