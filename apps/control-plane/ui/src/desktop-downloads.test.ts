import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { join } from "node:path";

import {
  NOMO_RELEASES_URL,
  NOMO_TUI_GUIDE_URL,
  NOMO_WEB_APP_URL,
} from "./desktop-downloads.ts";

const root = join(import.meta.dirname, "../../../..");
const sitePath = join(root, "site/index.html");
const constantsPath = join(root, "apps/control-plane/ui/src/desktop-downloads.ts");
const settingsPath = join(root, "apps/control-plane/ui/src/settings.tsx");

test("desktop destinations point at the releases page and the TUI guide", () => {
  assert.equal(NOMO_RELEASES_URL, "https://github.com/Dawe583/nomo/releases");
  assert.equal(
    NOMO_TUI_GUIDE_URL,
    "https://github.com/Dawe583/nomo/blob/main/docs/TUI-WORKSPACE.md",
  );
  assert.equal(NOMO_WEB_APP_URL, "https://nomo-vercel-services.vercel.app/");
});

test("no download URL for an unpublished desktop asset is advertised", async () => {
  for (const path of [sitePath, constantsPath]) {
    const text = await readFile(path, "utf8");
    assert.doesNotMatch(text, /\/releases\/download\//, path);
    assert.doesNotMatch(text, /SHA256SUMS/, path);
  }
});

test("the public page offers the releases page instead of a GUI binary", async () => {
  const site = await readFile(sitePath, "utf8");
  assert.match(site, new RegExp(NOMO_RELEASES_URL.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")));
  assert.doesNotMatch(site, /Download (macOS|Windows) GUI/);
  assert.match(site, /not currently published|not published/i);
  assert.match(site, /#terminal-setup/);
});

test("settings iOS steps name the canonical origin, never the dead deployment", async () => {
  const settings = await readFile(settingsPath, "utf8");
  assert.match(settings, /\bNOMO_WEB_APP_URL\b/);
  assert.doesNotMatch(settings, /void-tui\.vercel\.app/);
  assert.doesNotMatch(settings, /void-neon-ten\.vercel\.app/);
  assert.match(settings, /\$\{NOMO_WEB_APP_URL\}/);
});
