import test from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { listenControlPlane } from "./server.ts";
import { harnessPresetPatch } from "../../../packages/workbench/src/harness-settings.ts";

/**
 * The HTTP surface for the harness limits exists so an operator can change a
 * limit and see what it governs. Both halves matter: the round trip has to
 * apply, and a refused key has to read as refused, because an operator who
 * mistypes `maxQueuedRuns` and is answered "ok" has been told a lie about
 * their own configuration.
 */

test("PATCH /api/harness-settings applies a limit and GET reports it with its consumer", async (t) => {
  const directory = await mkdtemp(join(tmpdir(), "void-api-harness-settings-"));
  const server = await listenControlPlane({
    env: { NOMO_DATA_DIR: directory },
  });
  t.after(async () => {
    await server.close();
    await rm(directory, { recursive: true, force: true });
  });
  const origin = `http://127.0.0.1:${server.port}`;
  const patch = (body: unknown) =>
    fetch(origin + "/api/harness-settings", {
      method: "PATCH",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    });

  const before = (await (
    await fetch(origin + "/api/harness-settings")
  ).json()) as {
    settings: Record<string, number> & {
      maxQueuedRuns: number;
      maxRequestBytes: number;
    };
    rows: { key: string; value: number; changed: boolean; consumer: string }[];
  };
  assert.equal(before.settings.maxQueuedRuns, 20);
  // Every row names what the value governs, so a reader does not have to take
  // the operator-facing label's word for it.
  assert.equal(before.rows.length, Object.keys(before.settings).length);
  assert.deepEqual(
    before.rows.filter((row) => !row.changed).length,
    before.rows.length,
  );

  const applied = await patch({ maxQueuedRuns: 4, maxConcurrentRuns: 3 });
  assert.equal(applied.status, 200);
  const appliedBody = (await applied.json()) as {
    settings: { maxQueuedRuns: number; maxConcurrentRuns: number };
    rows: { key: string; value: number; changed: boolean }[];
  };
  assert.equal(appliedBody.settings.maxQueuedRuns, 4);
  assert.equal(appliedBody.settings.maxConcurrentRuns, 3);
  assert.equal(
    appliedBody.rows.find((row) => row.key === "maxQueuedRuns")!.changed,
    true,
  );
  // A row that did not change must not be marked changed by a neighbour's patch.
  assert.equal(
    appliedBody.rows.find((row) => row.key === "maxTurns")!.changed,
    false,
  );

  const after = (await (
    await fetch(origin + "/api/harness-settings")
  ).json()) as {
    settings: Record<string, number> & {
      maxQueuedRuns: number;
      maxConcurrentRuns: number;
    };
    rows: unknown[];
  };
  assert.equal(after.settings.maxQueuedRuns, 4);
  assert.equal(after.settings.maxConcurrentRuns, 3);
  assert.equal(after.rows.length, Object.keys(after.settings).length);

  // The advertised capability is the configured one. A client that sized
  // itself against the shipped constant here would be wrong about the only
  // thing this endpoint is for.
  const capabilities = (await (
    await fetch(origin + "/api/capabilities")
  ).json()) as {
    maxActiveRuns: number;
    maxQueuedRuns: number;
    maxRequestBytes: number;
  };
  assert.equal(capabilities.maxActiveRuns, 3);
  assert.equal(capabilities.maxQueuedRuns, 4);
  assert.equal(capabilities.maxRequestBytes, 65536);
});

test("PATCH /api/harness-settings refuses an unknown key rather than ignoring it", async (t) => {
  const directory = await mkdtemp(join(tmpdir(), "void-api-harness-unknown-"));
  const server = await listenControlPlane({
    env: { NOMO_DATA_DIR: directory },
  });
  t.after(async () => {
    await server.close();
    await rm(directory, { recursive: true, force: true });
  });
  const origin = `http://127.0.0.1:${server.port}`;
  const patch = (body: unknown) =>
    fetch(origin + "/api/harness-settings", {
      method: "PATCH",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    });

  const misspelt = await patch({ maxQueuedRunsLimit: 4 });
  assert.notEqual(misspelt.status, 200);
  const refused = (await misspelt.json()) as { message?: string };
  assert.match(refused.message ?? "", /Unknown harness setting/);

  // A non-number is refused as well; clamping it to the default would let a
  // surface claim a limit the operator never chose.
  const nonNumeric = await patch({ maxQueuedRuns: "4" });
  assert.notEqual(nonNumeric.status, 200);

  // Nothing from either refused patch may have been applied: the real key was
  // absent from the misspelled body, so it must still read as the default.
  const unchanged = (await (
    await fetch(origin + "/api/harness-settings")
  ).json()) as { settings: { maxQueuedRuns: number } };
  assert.equal(unchanged.settings.maxQueuedRuns, 20);
});

test("PATCH /api/harness-settings with a preset applies the whole level and GET names it", async (t) => {
  const directory = await mkdtemp(join(tmpdir(), "void-api-harness-preset-"));
  const server = await listenControlPlane({
    env: { NOMO_DATA_DIR: directory },
  });
  t.after(async () => {
    await server.close();
    await rm(directory, { recursive: true, force: true });
  });
  const origin = `http://127.0.0.1:${server.port}`;
  const patch = (body: unknown) =>
    fetch(origin + "/api/harness-settings", {
      method: "PATCH",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    });

  // The shipped defaults are the medium level, so a fresh workspace names
  // it rather than "custom": the operator has not deviated from any level yet.
  const initial = (await (
    await fetch(origin + "/api/harness-settings")
  ).json()) as { preset: string };
  assert.equal(initial.preset, "medium");

  const expected = harnessPresetPatch("high");
  const applied = await patch({ preset: "high" });
  assert.equal(applied.status, 200);
  const appliedBody = (await applied.json()) as {
    settings: Record<string, number>;
    preset: string;
    rows: unknown[];
  };
  assert.equal(appliedBody.preset, "high");
  // A preset sets every numeric limit, not the subset a profile happened to
  // name: a level that left stale values behind would be a half-applied profile.
  for (const [key, value] of Object.entries(expected))
    assert.equal(
      appliedBody.settings[key],
      value,
      `${key} should match the high preset`,
    );
  assert.equal(
    appliedBody.rows.length,
    Object.keys(appliedBody.settings).length,
  );

  const after = (await (
    await fetch(origin + "/api/harness-settings")
  ).json()) as { preset: string; settings: Record<string, number> };
  assert.equal(after.preset, "high");
  assert.equal(after.settings.maxQueuedRuns, expected.maxQueuedRuns);
});

test("PATCH /api/harness-settings refuses an unknown or mixed preset and applies nothing", async (t) => {
  const directory = await mkdtemp(
    join(tmpdir(), "void-api-harness-preset-refused-"),
  );
  const server = await listenControlPlane({
    env: { NOMO_DATA_DIR: directory },
  });
  t.after(async () => {
    await server.close();
    await rm(directory, { recursive: true, force: true });
  });
  const origin = `http://127.0.0.1:${server.port}`;
  const patch = (body: unknown) =>
    fetch(origin + "/api/harness-settings", {
      method: "PATCH",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    });

  const unknown = await patch({ preset: "bogus" });
  assert.equal(unknown.status, 409);
  assert.match(
    ((await unknown.json()) as { message?: string }).message ?? "",
    /Unknown harness preset bogus/,
  );

  // Mixing a level with a numeric limit would silently drop one intent, so
  // it is refused by name instead of applying whichever was read first.
  const mixed = await patch({ preset: "high", maxQueuedRuns: 4 });
  assert.equal(mixed.status, 409);
  assert.match(
    ((await mixed.json()) as { message?: string }).message ?? "",
    /Preset cannot be combined/,
  );

  const nonString = await patch({ preset: 42 });
  assert.equal(nonString.status, 409);
  assert.match(
    ((await nonString.json()) as { message?: string }).message ?? "",
    /Invalid preset/,
  );

  // None of the refused patches may have moved a limit: the workspace still
  // sits at the shipped defaults, which the GET names as the medium level.
  const unchanged = (await (
    await fetch(origin + "/api/harness-settings")
  ).json()) as { preset: string; settings: { maxQueuedRuns: number } };
  assert.equal(unchanged.preset, "medium");
  assert.equal(unchanged.settings.maxQueuedRuns, 20);
});
