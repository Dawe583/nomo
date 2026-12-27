/** Harness preset panel on the Settings page.
 *
 * The active level comes from the `preset` prop, which Settings passes from
 * its own /api/harness-settings query. A click PATCHes { preset } to the same
 * endpoint and invalidates queries, mirroring the preference actions in
 * settings.tsx. A refusal lands in ErrorBox through local state: the panel
 * never fails silently and never breaks the rest of Settings.
 */
import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { api } from "./api";
import { ErrorBox, useApi, useText } from "./ui";
import {
  activePresetName,
  isActivePreset,
  presetOptions,
  type HarnessPresetLevel,
} from "./harness-presets.ts";

// One sentence per level, true of the workbench preset values: which boolean
// features the level enables and how its limits compare.
const descriptions: Record<HarnessPresetLevel, readonly [string, string]> = {
  low: [
    "Nejnižší limity, všechny funkce vypnuté.",
    "Lowest limits, all features off.",
  ],
  medium: [
    "Blízko výchozím hodnotám, refinement zapnutý, webové nástroje vypnuté.",
    "Near the defaults, refinement on, web tools off.",
  ],
  high: [
    "Vyšší limity a souběžnost, webové nástroje zapnuté, vyhledávání relací vypnuté.",
    "Higher limits and concurrency, web tools on, session search off.",
  ],
  xhigh: [
    "Hodnoty blízko maximům specifikace, všechny funkce zapnuté.",
    "Values near specification maxima, all features on.",
  ],
  max: [
    "Většina hodnot na svých maximech specifikace, všechny funkce zapnuté.",
    "Most values at their specification maxima, all features on.",
  ],
  absolute: [
    "Každá hodnota na svém maximu specifikace, všechny funkce zapnuté.",
    "Every value at its specification maximum, all features on.",
  ],
};

export function HarnessPresets({ preset }: { preset?: string }) {
  const t = useText(),
    client = useQueryClient();
  // Same query key Settings already owns, so this shares its cache. It exists
  // only to surface a failed load in ErrorBox; the active level is the prop.
  const query = useApi("/api/harness-settings");
  const [busy, setBusy] = useState(false),
    [error, setError] = useState<unknown>();
  const active = activePresetName(preset);
  const activeLabel =
    preset === undefined
      ? t("zatím nenačteno", "not loaded yet")
      : active === "custom"
        ? t("Vlastní", "Custom")
        : (presetOptions.find((option) => option.level === active)?.label ??
          active);

  async function select(level: HarnessPresetLevel) {
    setBusy(true);
    setError(undefined);
    try {
      await api("/api/harness-settings", "PATCH", { preset: level });
      await client.invalidateQueries();
    } catch (e) {
      setError(e);
    } finally {
      setBusy(false);
    }
  }

  return (
    <section
      className="settings-presets"
      aria-labelledby="harness-presets-heading"
      aria-busy={busy}
    >
      <h2 id="harness-presets-heading">
        {t("Výkon harnessu", "Harness performance")}
      </h2>
      <p>
        {t(
          "Preset nastaví všechny limity harnessu najednou.",
          "A preset sets all harness limits at once.",
        )}
      </p>
      <ErrorBox error={query.error ?? error} />
      <p className="preset-active">
        {t("Aktivní", "Active")}: {activeLabel}
      </p>
      <div className="preset-grid">
        {presetOptions.map((option) => {
          const isActive = isActivePreset(preset, option.level);
          const [cs, en] = descriptions[option.level];
          return (
            <button
              key={option.level}
              type="button"
              className={"preset-button" + (isActive ? " primary" : "")}
              aria-pressed={isActive}
              disabled={busy}
              onClick={() => void select(option.level)}
            >
              <span className="preset-label">
                {option.label}
                {isActive ? ` (${t("aktivní", "active")})` : ""}
              </span>
              <span className="preset-desc">{t(cs, en)}</span>
            </button>
          );
        })}
      </div>
    </section>
  );
}
