/**
 * Pins the public origin that cloud OAuth callbacks are built from.
 *
 * The default used to be `https://void-tui.vercel.app`, an origin the project
 * left in late 2026; the deployment answers `DEPLOYMENT_NOT_FOUND`, so a
 * provider callback registered against it can never complete. These tests hold
 * the canonical production origin in place and prove that the documented
 * `NOMO_PUBLIC_ORIGIN` override still wins, including when it is written with
 * trailing slashes.
 *
 * The tests are pure: no database, no network, no provider call. They exercise
 * the exported builder that `integrationStatus` reports and the `/start` route
 * uses for `redirect_uri`.
 */
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { callbackBase } from "./integrations.mjs";

const CANONICAL = "https://nomo-vercel-services.vercel.app";
const PATH = "/api/integrations";
const source = readFileSync(new URL("./integrations.mjs", import.meta.url), "utf8");

function withPublicOrigin(value, run) {
  const previous = process.env.NOMO_PUBLIC_ORIGIN;
  if (value === undefined) delete process.env.NOMO_PUBLIC_ORIGIN;
  else process.env.NOMO_PUBLIC_ORIGIN = value;
  try {
    return run();
  } finally {
    if (previous === undefined) delete process.env.NOMO_PUBLIC_ORIGIN;
    else process.env.NOMO_PUBLIC_ORIGIN = previous;
  }
}

test("callback base defaults to the canonical production origin", () => {
  withPublicOrigin(undefined, () => {
    assert.equal(callbackBase(), CANONICAL + PATH);
    assert.equal(new URL(callbackBase()).origin, CANONICAL);
  });
});

test("an empty NOMO_PUBLIC_ORIGIN keeps the canonical default", () => {
  withPublicOrigin("", () => assert.equal(callbackBase(), CANONICAL + PATH));
});

test("NOMO_PUBLIC_ORIGIN override wins and is joined exactly once", () => {
  for (const origin of [
    "https://nomo.example.test",
    "https://nomo.example.test/",
    "https://nomo.example.test///",
  ])
    withPublicOrigin(origin, () => {
      const base = callbackBase();
      assert.equal(base, "https://nomo.example.test" + PATH);
      assert.equal(base.split(PATH).length - 1, 1);
      assert.ok(!base.includes("//api/"), base);
      assert.equal(base + "/github/callback", "https://nomo.example.test" + PATH + "/github/callback");
    });
});

test("the override is read per call, not captured at import", () => {
  withPublicOrigin("https://first.example.test", () =>
    assert.equal(callbackBase(), "https://first.example.test" + PATH),
  );
  withPublicOrigin(undefined, () =>
    assert.equal(callbackBase(), CANONICAL + PATH),
  );
});

test("the dead void-tui origin is not a default or a fallback", () => {
  assert.ok(!source.includes("void-tui.vercel.app"));
  assert.match(source, /DEFAULT_PUBLIC_ORIGIN\s*=\s*"https:\/\/nomo-vercel-services\.vercel\.app"/);
  withPublicOrigin(undefined, () => {
    assert.ok(!callbackBase().includes("void-tui"));
  });
});

test("integrationStatus and the start route both build from callbackBase", () => {
  assert.match(source, /callbackBase:\s*callbackBase\(\)/);
  assert.match(source, /callbackBase\(\)\s*\+\s*"\/"\s*\+\s*id\s*\+\s*"\/callback"/);
});
