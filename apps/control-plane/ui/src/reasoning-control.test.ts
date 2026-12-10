import test from "node:test";
import assert from "node:assert/strict";

import {
  reasoningControlAvailable,
  reasoningModes,
  reasoningRequestControl,
} from "./reasoning-control.ts";

test("reasoning control follows the host capability exactly", () => {
  const local = {
    api: true,
    modes: ["provider-default", "enabled", "disabled"],
    effort: false,
    budgetTokens: false,
    modelDependent: true,
  };
  assert.deepEqual(reasoningModes(local), ["provider-default", "enabled", "disabled"]);
  assert.equal(reasoningControlAvailable(local), true);
  assert.deepEqual(reasoningRequestControl(local, "enabled"), { mode: "enabled" });

  assert.equal(reasoningControlAvailable(undefined), false);
  assert.equal(reasoningRequestControl(undefined, "enabled"), undefined);
  assert.equal(
    reasoningRequestControl({ api: false, modes: [] }, "enabled"),
    undefined,
    "a cloud host never receives a control it explicitly does not implement",
  );
});

test("unknown or malformed reasoning modes are never offered or sent", () => {
  const capabilities = { api: true, modes: ["enabled", "adaptive", null, "disabled"] };
  assert.deepEqual(reasoningModes(capabilities), ["enabled", "disabled"]);
  assert.equal(reasoningRequestControl(capabilities, "adaptive"), undefined);
  assert.equal(reasoningRequestControl({ api: true, modes: "enabled" }, "enabled"), undefined);
});
