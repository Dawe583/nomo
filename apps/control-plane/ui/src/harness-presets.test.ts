import test from "node:test";
import assert from "node:assert/strict";
import {
  activePresetName,
  isActivePreset,
  isPresetLevel,
  presetLevels,
  presetOptions,
} from "./harness-presets.ts";

test("presetLevels lists the six levels in workbench order, without custom", () => {
  assert.deepStrictEqual(presetLevels, [
    "low",
    "medium",
    "high",
    "xhigh",
    "max",
    "absolute",
  ]);
});

test("presetOptions follow the level order and carry a label each", () => {
  assert.deepStrictEqual(
    presetOptions.map((option) => option.level),
    [...presetLevels],
  );
  for (const option of presetOptions)
    assert.ok(option.label.length > 0, option.level);
});

test("activePresetName passes each level name through", () => {
  for (const level of presetLevels)
    assert.strictEqual(activePresetName(level), level);
});

test("activePresetName maps custom and unknown values to custom", () => {
  assert.strictEqual(activePresetName("custom"), "custom");
  assert.strictEqual(activePresetName("ultra"), "custom");
  assert.strictEqual(activePresetName(""), "custom");
  assert.strictEqual(activePresetName(undefined), "custom");
  assert.strictEqual(activePresetName(null), "custom");
  assert.strictEqual(activePresetName(42), "custom");
  assert.strictEqual(activePresetName({ level: "low" }), "custom");
});

test("isPresetLevel accepts only the six level names", () => {
  for (const level of presetLevels) assert.ok(isPresetLevel(level));
  assert.ok(!isPresetLevel("custom"));
  assert.ok(!isPresetLevel("LOW"));
  assert.ok(!isPresetLevel(undefined));
  assert.ok(!isPresetLevel(0));
});

test("isActivePreset marks exactly the reported level", () => {
  assert.ok(isActivePreset("high", "high"));
  assert.ok(!isActivePreset("high", "low"));
  assert.ok(!isActivePreset("high", "absolute"));
});

test("isActivePreset marks nothing for custom, unknown or missing values", () => {
  for (const level of presetLevels) {
    assert.ok(!isActivePreset("custom", level), `custom vs ${level}`);
    assert.ok(!isActivePreset("ultra", level), `ultra vs ${level}`);
    assert.ok(!isActivePreset(undefined, level), `undefined vs ${level}`);
  }
});
