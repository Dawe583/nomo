/** Pure preset metadata for the Settings panel: the six levels and which of
 * them, if any, the API reported as active. Free of React so the level order
 * and the active derivation run under node --test without a browser. */
export const presetLevels = [
  "low",
  "medium",
  "high",
  "xhigh",
  "max",
  "absolute",
] as const;

export type HarnessPresetLevel = (typeof presetLevels)[number];

/** What the API reports: a level name when the settings match a preset
 * exactly, or "custom" when they match none of them. */
export type HarnessPresetName = HarnessPresetLevel | "custom";

export type HarnessPresetOption = {
  readonly level: HarnessPresetLevel;
  readonly label: string;
};

export const presetOptions: readonly HarnessPresetOption[] = [
  { level: "low", label: "Low" },
  { level: "medium", label: "Medium" },
  { level: "high", label: "High" },
  { level: "xhigh", label: "XHigh" },
  { level: "max", label: "Max" },
  { level: "absolute", label: "Absolute" },
];

export function isPresetLevel(value: unknown): value is HarnessPresetLevel {
  return (
    typeof value === "string" &&
    (presetLevels as readonly string[]).includes(value)
  );
}

/** The active preset name for a reported value. Anything that is not one of
 * the six levels, including "custom" itself, an unknown string, a missing
 * value and a non-string, maps to "custom": no level is active rather than
 * guessing one. */
export function activePresetName(preset: unknown): HarnessPresetName {
  return isPresetLevel(preset) ? preset : "custom";
}

export function isActivePreset(
  preset: unknown,
  level: HarnessPresetLevel,
): boolean {
  return activePresetName(preset) === level;
}
