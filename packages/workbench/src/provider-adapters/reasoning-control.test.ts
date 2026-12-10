import test from "node:test";
import assert from "node:assert/strict";

import {
  anthropicReasoningRequest,
  assertNoReasoningControl,
  assertReasoningControlSupported,
  parseReasoningControl,
  reasoningControlSupport,
  ReasoningControlError,
} from "./reasoning-control.ts";

test("reasoning control parser accepts only the exact mode object", () => {
  assert.equal(parseReasoningControl(undefined), undefined);
  for (const mode of ["provider-default", "enabled", "disabled"] as const) {
    assert.deepEqual(parseReasoningControl({ mode }), { mode });
  }
  for (const value of [
    null,
    [],
    "enabled",
    {},
    { mode: "adaptive" },
    { mode: "enabled", effort: "high" },
    { mode: undefined },
  ]) {
    assert.throws(
      () => parseReasoningControl(value),
      (error: unknown) => {
        assert.ok(error instanceof ReasoningControlError);
        assert.equal(error.code, "invalid_reasoning");
        return true;
      },
      JSON.stringify(value),
    );
  }
});

test("source-backed Anthropic matrix distinguishes supported, unsupported and unknown", () => {
  const sonnet55 = reasoningControlSupport("anthropic-messages", "claude-sonnet-5-5");
  assert.equal(sonnet55.enabled.status, "supported");
  assert.equal(sonnet55.disabled.status, "unsupported");
  assert.match(sonnet55.evidence, /platform\.claude\.com/);

  const haiku55 = reasoningControlSupport("anthropic-messages", "claude-haiku-5-5");
  assert.equal(haiku55.enabled.status, "supported");
  assert.equal(haiku55.disabled.status, "supported");

  const sonnet45 = reasoningControlSupport("anthropic-messages", "claude-sonnet-4-5");
  assert.equal(sonnet45.enabled.status, "unsupported");
  assert.equal(sonnet45.disabled.status, "supported");

  const dated = reasoningControlSupport("anthropic-messages", "claude-sonnet-4-5-20250929");
  assert.equal(dated.enabled.status, sonnet45.enabled.status);
  assert.equal(dated.disabled.status, sonnet45.disabled.status);

  for (const support of [
    reasoningControlSupport("anthropic-messages", "claude-unlisted"),
    reasoningControlSupport("openai-responses", "gpt-5.4"),
  ]) {
    assert.equal(support.enabled.status, "unknown");
    assert.equal(support.disabled.status, "unknown");
  }
});

test("provider-default is always safe and non-default control fails closed", () => {
  assert.doesNotThrow(() =>
    assertReasoningControlSupported("openai-completions", "fixture", {
      mode: "provider-default",
    }),
  );
  assert.throws(
    () =>
      assertReasoningControlSupported("openai-completions", "fixture", {
        mode: "enabled",
      }),
    /unknown for fixture/,
  );
  assert.throws(
    () => assertNoReasoningControl("openai-completions", { mode: "disabled" }),
    /not implemented for openai-completions/,
  );
  assert.doesNotThrow(() =>
    assertNoReasoningControl("openai-completions", { mode: "provider-default" }),
  );
});

test("Anthropic request mapping emits only validated exact wire shapes", () => {
  assert.deepEqual(
    anthropicReasoningRequest("claude-sonnet-5-5", { mode: "provider-default" }),
    {},
  );
  assert.deepEqual(
    anthropicReasoningRequest("claude-sonnet-5-5", { mode: "enabled" }),
    { thinking: { type: "adaptive", display: "summarized" } },
  );
  assert.deepEqual(
    anthropicReasoningRequest("claude-haiku-5-5", { mode: "disabled" }),
    { thinking: { type: "disabled" } },
  );
  assert.throws(
    () => anthropicReasoningRequest("claude-sonnet-5-5", { mode: "disabled" }),
    /unsupported for claude-sonnet-5-5/,
  );
  assert.throws(
    () => anthropicReasoningRequest("claude-unlisted", { mode: "enabled" }),
    /unknown for claude-unlisted/,
  );
});
