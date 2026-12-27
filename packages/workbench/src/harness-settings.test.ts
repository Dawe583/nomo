import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import {
  HARNESS_SETTINGS,
  rewardCostLatencyWeights,
  HARNESS_TEXT_SETTINGS,
  clampHarnessSetting,
  defaultHarnessSettings,
  harnessSettingsPatch,
  harnessSettingsView,
  harnessTextSettingsPatch,
  harnessTextSettingRejection,
  harnessTextSettingsView,
  resolveHarnessSettings,
  resolveHarnessTextSettings,
  compareVariants,
  variantIdentity,
  HARNESS_PRESET_LEVELS,
  HARNESS_PRESETS,
  expandHarnessPresetPatch,
  harnessPreset,
  harnessPresetName,
  harnessPresetPatch,
  harnessPresetView,
  type HarnessPreset,
  type HarnessPresetLevel,
  type HarnessSettingKey,
} from "./harness-settings.ts";
import { HOOK_TIMEOUT_BOUNDS, HOOK_TIMEOUT_MS } from "./agents.ts";

/**
 * The harness settings table is the operator's contract with the run path, so
 * these tests are about the properties a caller depends on rather than about
 * the shape of any one row: a clamp that does not clamp, a load that accepts a
 * hand-edited value, or a knob whose bound disagrees with the code it governs.
 */

/** The package files a spec may name as its consumer file. Static and
 * string-keyed, so it is a plain record rather than a map. */
const CONSUMER_FILES = [
  "index.ts",
  "provider.ts",
  "gui.ts",
  "agents.ts",
  "harness-settings.ts",
] as const;

const consumerSource = (file: (typeof CONSUMER_FILES)[number]) =>
  readFileSync(new URL(file, import.meta.url), "utf8");

test("every setting names a consumer, so no knob is decorative", () => {
  for (const [key, spec] of Object.entries(HARNESS_SETTINGS)) {
    assert.ok(spec.consumers.length > 0, `${key} has no consumer`);
    assert.ok(
      CONSUMER_FILES.includes(spec.consumerFile),
      `${key} names an unknown file`,
    );
    assert.ok(spec.label.length > 0, `${key} has no label`);
    assert.ok(spec.description.length > 0, `${key} has no description`);
    assert.ok(
      spec.min <= spec.default && spec.default <= spec.max,
      `${key} default ${spec.default} is outside ${spec.min}..${spec.max}`,
    );
    // Some settings use 0 to mean "unlimited/off" (e.g. maxContinuations,
    // maxRunTokens, contextEntryLimit). For all others the floor is 1.
    const zeroMeansUnlimited = [
      "maxContinuations",
      "maxRunTokens",
      "contextEntryLimit",
      "refinementEnabled",
      "refinementCooldownMs",
      "webToolsEnabled",
      ,
      "sessionSearchEnabled",
      ,
      "autoCompactMessages",
      "rewardCostWeight",
      "rewardLatencyWeight",
    ];
    if (!zeroMeansUnlimited.includes(key)) {
      assert.ok(spec.min > 0, `${key} allows zero or negative`);
    }
  }
});

test("every declared consumer names a symbol the named file actually defines", () => {
  // A consumer that names a function this package does not define is a
  // documentation claim, not a contract. Reading the named file is what makes
  // the table falsifiable: rename or delete a consumer and this fails.
  for (const [key, spec] of Object.entries(HARNESS_SETTINGS)) {
    const source = consumerSource(spec.consumerFile);
    for (const symbol of spec.consumers)
      assert.ok(
        new RegExp(`\\b${symbol}\\s*[(<]|\\b${symbol}\\s*[:=]`).test(source),
        `${key} names consumer ${symbol}, which is not defined in ${spec.consumerFile}`,
      );
  }
});

test("every selection names a consumer, so no choice is decorative", () => {
  // The numeric table's rule applies to the selection table too: a knob
  // nothing reads is a claim the operator cannot verify.
  for (const [key, spec] of Object.entries(HARNESS_TEXT_SETTINGS)) {
    assert.ok(spec.consumers.length > 0, `${key} has no consumer`);
    assert.ok(
      CONSUMER_FILES.includes(spec.consumerFile),
      `${key} names an unknown file`,
    );
    assert.ok(spec.label.length > 0, `${key} has no label`);
    assert.ok(spec.description.length > 0, `${key} has no description`);
    assert.ok(spec.maxLength > 0, `${key} has no length bound`);
  }
});

test("every declared selection consumer names a symbol the named file defines", () => {
  for (const [key, spec] of Object.entries(HARNESS_TEXT_SETTINGS)) {
    const source = consumerSource(spec.consumerFile);
    for (const symbol of spec.consumers)
      assert.ok(
        new RegExp(`\\b${symbol}\\s*[(<]|\\b${symbol}\\s*[:=]`).test(source),
        `${key} names consumer ${symbol}, which is not defined in ${spec.consumerFile}`,
      );
  }
});

test("a model id is refused for its shape and its length, and named when it is", () => {
  assert.equal(harnessTextSettingRejection("refinementModel", ""), null);
  assert.equal(harnessTextSettingRejection("refinementModel", "gpt-4o"), null);
  assert.equal(
    harnessTextSettingRejection("refinementModel", "vendor/model-v2:1"),
    null,
  );
  assert.match(
    harnessTextSettingRejection("refinementModel", "bad id") ?? "",
    /Invalid refinementModel/,
  );
  assert.match(
    harnessTextSettingRejection("refinementModel", 7) ?? "",
    /expected a string, got number/,
  );
  assert.match(
    harnessTextSettingRejection("refinementModel", "x".repeat(129)) ?? "",
    /at most 128 characters, got 129/,
  );
});

test("a selection patch refuses an unknown key and a malformed value by name", () => {
  assert.throws(
    () => harnessTextSettingsPatch({ reviewerModel: "gpt-4o" }),
    /Unknown harness selection reviewerModel\. Known: refinementModel\./,
  );
  assert.throws(
    () => harnessTextSettingsPatch({ refinementModel: "bad id" }),
    /Invalid refinementModel/,
  );
  assert.deepEqual(harnessTextSettingsPatch({ refinementModel: "gpt-4o" }), {
    refinementModel: "gpt-4o",
  });
});

test("a stored state file cannot inject a model id the validator refuses", () => {
  const resolved = resolveHarnessTextSettings({
    refinementModel: "bad id",
    other: "gpt-4o",
  });
  assert.equal(resolved.refinementModel, "");
  assert.equal(
    resolveHarnessTextSettings({ refinementModel: "gpt-4o" }).refinementModel,
    "gpt-4o",
  );
  assert.deepEqual(resolveHarnessTextSettings(undefined).refinementModel, "");
});

test("the selection view names the consumer and marks a value that is not the default", () => {
  const rows = harnessTextSettingsView({ refinementModel: "gpt-4o" });
  assert.equal(rows.length, 1);
  assert.equal(rows[0]!.key, "refinementModel");
  assert.equal(rows[0]!.consumer, "serveHarnessBoundary");
  assert.equal(rows[0]!.changed, true);
  assert.equal(
    harnessTextSettingsView({ refinementModel: "" })[0]!.changed,
    false,
  );
});

test("the hook timeout bounds are the ones runHook actually enforces", () => {
  // The table restates these numbers so it can be read as the operator's
  // contract. If runHook's real bounds move, this is the test that says so
  // instead of letting the table promise a limit the runner will not keep.
  assert.equal(HARNESS_SETTINGS.hookTimeoutMs.default, HOOK_TIMEOUT_MS);
  assert.equal(HARNESS_SETTINGS.hookTimeoutMs.min, HOOK_TIMEOUT_BOUNDS.min);
  assert.equal(HARNESS_SETTINGS.hookTimeoutMs.max, HOOK_TIMEOUT_BOUNDS.max);
});

test("a value outside the bounds is clamped, not refused", () => {
  assert.equal(clampHarnessSetting("maxQueuedRuns", 5), 5);
  assert.equal(clampHarnessSetting("maxQueuedRuns", 0), 1);
  assert.equal(clampHarnessSetting("maxQueuedRuns", 1e9), 1000);
  assert.equal(clampHarnessSetting("maxRunTimeoutMs", -1), 1000);
});

test("a value that is not a limit falls back to the default", () => {
  // "Not a number" is not a limit an operator chose, and picking the nearest
  // number would invent a choice they never made.
  for (const bad of ["20", null, undefined, NaN, Infinity, {}, []]) {
    assert.equal(
      clampHarnessSetting("maxTurns", bad),
      HARNESS_SETTINGS.maxTurns.default,
      `${String(bad)} did not fall back to the default`,
    );
  }
});

test("a fractional value is rounded, because a turn count cannot be 20.5", () => {
  assert.equal(clampHarnessSetting("maxTurns", 20.4), 20);
  assert.equal(clampHarnessSetting("maxTurns", 7.6), 8);
});

test("reward weights keep decimal precision, clamp and reach the reward helper", () => {
  assert.equal(clampHarnessSetting("rewardCostWeight", 1.23456789), 1.234568);
  assert.equal(clampHarnessSetting("rewardLatencyWeight", 0.0000004), 0);
  assert.equal(clampHarnessSetting("rewardCostWeight", -1), 0);
  assert.equal(clampHarnessSetting("rewardLatencyWeight", 2), 1);
  const settings = resolveHarnessSettings({
    rewardCostWeight: 2.5,
    rewardLatencyWeight: 0.002,
  });
  assert.deepEqual(rewardCostLatencyWeights(settings), {
    cost: 2.5,
    latency: 0.002,
  });
});

test("a stored state file cannot widen a limit past its bound", () => {
  // A hand-edited or truncated state file must not be able to put the run
  // path in range of a limit nobody chose through the settings surface.
  const resolved = resolveHarnessSettings({
    maxQueuedRuns: 100000,
    maxRunTimeoutMs: 0,
    maxTurns: "500",
  });
  assert.equal(resolved.maxQueuedRuns, 1000);
  assert.equal(resolved.maxRunTimeoutMs, 1000);
  assert.equal(resolved.maxTurns, HARNESS_SETTINGS.maxTurns.default);
});

test("a workspace with no stored settings gets a complete in-range set", () => {
  const resolved = resolveHarnessSettings(undefined);
  assert.deepEqual(resolved, defaultHarnessSettings());
  for (const key of Object.keys(HARNESS_SETTINGS) as HarnessSettingKey[])
    assert.ok(
      resolved[key] >= HARNESS_SETTINGS[key].min &&
        resolved[key] <= HARNESS_SETTINGS[key].max,
      `${key} default is out of range`,
    );
});

test("an unknown key is refused by name, never silently dropped", () => {
  // A misspelled limit that returns 200 looks applied to the operator while
  // changing nothing, which is the failure this refuses.
  assert.throws(
    () => harnessSettingsPatch({ maxTurn: 5 }),
    /Unknown harness setting maxTurn\./,
  );
  assert.throws(
    () => harnessSettingsPatch({ permissionMode: "normal" }),
    /Unknown harness setting permissionMode\./,
  );
});

test("a non-numeric patch value is refused rather than clamped to a default", () => {
  // Clamping is for a number that is out of range. A string is a wrong type,
  // and quietly substituting the default would report success for a change
  // that was never applied.
  assert.throws(
    () => harnessSettingsPatch({ maxTurns: "5" }),
    /expected a number/,
  );
  assert.throws(
    () => harnessSettingsPatch({ maxTurns: null }),
    /expected a number/,
  );
});

test("a valid patch is clamped on the way in", () => {
  assert.deepEqual(harnessSettingsPatch({ maxQueuedRuns: 0 }), {
    maxQueuedRuns: 1,
  });
  assert.deepEqual(harnessSettingsPatch({ maxTurns: 8 }), { maxTurns: 8 });
  assert.deepEqual(harnessSettingsPatch({}), {});
});

test("the view names the consumer and marks a value that is not the default", () => {
  const view = harnessSettingsView({
    ...defaultHarnessSettings(),
    maxQueuedRuns: 5,
  });
  const queued = view.find((row) => row.key === "maxQueuedRuns");
  assert.ok(queued);
  assert.equal(queued.value, 5);
  assert.equal(queued.changed, true);
  assert.match(queued.consumer, /startSession/);
  const turns = view.find((row) => row.key === "maxTurns");
  assert.equal(turns?.changed, false);
});

const variant = (
  settings: Record<string, unknown> = {},
  overrides: Record<string, string> = {},
) =>
  variantIdentity({
    settings,
    promptPreamble: "preamble",
    model: "provider/model",
    ...overrides,
  });

test("a variant id is a digest over every axis and never holds the preamble text", () => {
  const identity = variant();
  assert.match(identity.variantId, /^sha256:[0-9a-f]{64}$/);
  assert.equal(identity.variantId, variant().variantId);
  assert.equal(
    identity.axes.autoCompactMessages,
    HARNESS_SETTINGS.autoCompactMessages.default,
  );
  assert.equal(identity.axes.model, "provider/model");
  assert.match(String(identity.axes.promptPreamble), /^sha256:/);
  assert.doesNotMatch(JSON.stringify(identity), /"preamble"/);
  assert.notEqual(
    variant({}, { model: "provider/other" }).variantId,
    identity.variantId,
  );
});

test("variants differing only in autoCompactMessages are comparable on that axis", () => {
  const result = compareVariants(
    variant(),
    variant({ autoCompactMessages: 75 }),
  );
  assert.deepEqual(result, {
    comparable: true,
    changedAxis: "autoCompactMessages",
  });
  assert.deepEqual(compareVariants(variant(), variant()), {
    comparable: true,
    changedAxis: null,
  });
});

test("variants differing in two axes are refused", () => {
  const result = compareVariants(
    variant(),
    variant({ autoCompactMessages: 75, maxToolResultCharacters: 32000 }),
  );
  assert.equal(result.comparable, false);
  assert.ok(!result.comparable);
  assert.deepEqual(result.changedAxes, [
    "autoCompactMessages",
    "maxToolResultCharacters",
  ]);
  assert.equal(
    compareVariants(
      variant(),
      variant({}, { promptPreamble: "other", model: "a/b" }),
    ).comparable,
    false,
  );
});

test("a hand-edited identity and unknown settings are refused", () => {
  const edited = { ...variant(), axes: { ...variant().axes, maxTurns: 1 } };
  assert.equal(compareVariants(variant(), edited).comparable, false);
  assert.throws(
    () => variant({ notASetting: 1 }),
    /Unknown harness setting notASetting/,
  );
  assert.throws(() => variant({}, { model: "bad model" }), /model/);
});

/** Preset-based harness settings tests. */

test("HARNESS_PRESET_LEVELS export value", () => {
  assert.deepStrictEqual(HARNESS_PRESET_LEVELS, [
    "low",
    "medium",
    "high",
    "xhigh",
    "max",
    "absolute",
  ]);
});

test("HarnessPresetLevel type is a string literal union", () => {
  type L = HarnessPresetLevel;
  const x: L = "low"; // okay if type is correct
  assert.ok(true);
});

test("HarnessPreset has all required fields", () => {
  const p: HarnessPreset = HARNESS_PRESETS.low;
  assert.equal(p.level, "low");
  assert.ok(p.label.length > 0);
  assert.ok(p.description.length > 0);
  assert.equal(
    Object.keys(p.values).length,
    Object.keys(HARNESS_SETTINGS).length,
  );
});

test("HARNESS_PRESETS exported and covers all levels", () => {
  for (const level of HARNESS_PRESET_LEVELS) {
    assert.ok(
      level in HARNESS_PRESETS,
      `${level} missing from HARNESS_PRESETS`,
    );
  }
});

test("every preset covers every HARNESS_SETTINGS key and clamps within bounds", () => {
  for (const level of HARNESS_PRESET_LEVELS) {
    const preset = HARNESS_PRESETS[level];
    for (const key of Object.keys(HARNESS_SETTINGS) as HarnessSettingKey[]) {
      const spec = HARNESS_SETTINGS[key];
      const val = preset.values[key];
      assert.ok(
        val >= spec.min && val <= spec.max,
        `${level} ${key}=${val} outside ${spec.min}..${spec.max}`,
      );
    }
  }
});

test("absolute values equal spec max for all keys", () => {
  for (const key of Object.keys(HARNESS_SETTINGS) as HarnessSettingKey[]) {
    const spec = HARNESS_SETTINGS[key];
    const absVal = HARNESS_PRESETS["absolute"].values[key];
    assert.strictEqual(
      absVal,
      spec.max,
      `${key} absolute value should equal spec.max`,
    );
  }
});

test("labels and descriptions are non-empty and unique per level", () => {
  const levels = HARNESS_PRESET_LEVELS;
  const labels = levels.map((l) => HARNESS_PRESETS[l].label);
  const descs = levels.map((l) => HARNESS_PRESETS[l].description);
  for (const l of labels) assert.ok(l.length > 0);
  for (const d of descs) assert.ok(d.length > 0);
  const uniqueLabels = new Set(labels);
  assert.ok(
    uniqueLabels.size === levels.length,
    "labels not unique: " + JSON.stringify(labels),
  );
  const uniqueDescs = new Set(descs);
  assert.ok(
    uniqueDescs.size === levels.length,
    "descriptions not unique: " + JSON.stringify(descs),
  );
});

test("harnessPreset trims/lowercases and rejects unknown by name", () => {
  // valid - lowercase
  assert.strictEqual(harnessPreset("low").level, "low");
  // valid - uppercase trimmed/lowercased
  assert.strictEqual(harnessPreset("MEDIUM").level, "medium");
  // valid - spaces trimmed
  assert.strictEqual(harnessPreset("  low  ").level, "low");
  // unknown throws
  assert.throws(
    () => harnessPreset("nonexistent"),
    /Unknown harness preset nonexistent/,
  );
  assert.throws(() => harnessPreset(""), /Unknown harness preset/);
});

test("harnessPresetPatch returns a copy (mutating result does not mutate HARNESS_PRESETS)", () => {
  const patch = harnessPresetPatch("low");
  // Mutate the returned copy at runtime: its type is readonly because the
  // registry values are, and the property under test is that the copy is
  // detached from HARNESS_PRESETS, not that the type permits the write.
  Reflect.set(patch, "maxTurns", 999);
  // HARNESS_PRESETS.low values should be unchanged
  assert.strictEqual(HARNESS_PRESETS.low.values.maxTurns, 3);
  // patch result is a fresh copy each call
  const patch2 = harnessPresetPatch("low");
  assert.strictEqual(patch2.maxTurns, 3);
});

test("harnessPresetName reports exact matches and custom", () => {
  // medium preset match
  assert.strictEqual(
    harnessPresetName({ ...HARNESS_PRESETS.medium.values }),
    "medium",
  );
  // absolute preset match
  assert.strictEqual(
    harnessPresetName({ ...HARNESS_PRESETS.absolute.values }),
    "absolute",
  );
  // custom for a full settings object that deviates from every level
  assert.strictEqual(
    harnessPresetName({ ...HARNESS_PRESETS.low.values, maxTurns: 5 }),
    "custom",
  );
  // low preset match
  assert.strictEqual(
    harnessPresetName({ ...HARNESS_PRESETS.low.values }),
    "low",
  );
});

test("harnessPresetName respects HARNESS_PRESET_LEVELS order for first match", () => {
  assert.strictEqual(harnessPresetName(HARNESS_PRESETS.low.values), "low");
  assert.strictEqual(
    harnessPresetName(HARNESS_PRESETS.absolute.values),
    "absolute",
  );
});

test("harnessPresetView returns array with active flag", () => {
  const view = harnessPresetView(HARNESS_PRESETS.medium.values);
  assert.ok(view.length === HARNESS_PRESET_LEVELS.length);
  // exactly one level should be active (the one matching these settings)
  const activeCount = view.filter((v) => v.active).length;
  assert.ok(activeCount >= 1, "at least one level should be active");
  // the medium level should be active
  const mediumEntry = view.find((v) => v.level === "medium");
  assert.ok(mediumEntry !== undefined);
  assert.ok(mediumEntry.active === true);
  // low should NOT be active when viewing medium settings
  const lowEntry = view.find((v) => v.level === "low");
  assert.ok(lowEntry !== undefined);
  assert.ok(lowEntry.active === false);
});

test("harnessPresetView labels and descriptions match preset", () => {
  const view = harnessPresetView(HARNESS_PRESETS.xhigh.values);
  for (const entry of view) {
    assert.ok(entry.label.length > 0, `${entry.level} label empty`);
    assert.ok(entry.description.length > 0, `${entry.level} description empty`);
  }
});

test("expandHarnessPresetPatch passes a body without preset through unchanged", () => {
  const body = { maxQueuedRuns: 4 };
  assert.strictEqual(expandHarnessPresetPatch(body), body);
});

test("expandHarnessPresetPatch expands a level to its whole profile", () => {
  assert.deepEqual(expandHarnessPresetPatch({ preset: "high" }), {
    ...HARNESS_PRESETS.high.values,
  });
  // The expansion is a fresh object: mutating it never touches the registry.
  const expanded = expandHarnessPresetPatch({ preset: "low" });
  Reflect.set(expanded, "maxTurns", 999);
  assert.strictEqual(HARNESS_PRESETS.low.values.maxTurns, 3);
});

test("expandHarnessPresetPatch refuses mixed, non-string and unknown presets by name", () => {
  assert.throws(
    () => expandHarnessPresetPatch({ preset: "high", maxQueuedRuns: 4 }),
    /Preset cannot be combined with other settings \(maxQueuedRuns\)/,
  );
  assert.throws(
    () => expandHarnessPresetPatch({ preset: 42 }),
    /Invalid preset: expected a string level, got number/,
  );
  assert.throws(
    () => expandHarnessPresetPatch({ preset: "bogus" }),
    /Unknown harness preset bogus/,
  );
});
