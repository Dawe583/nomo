/**
 * Guards the public downloads page against advertising an origin that no
 * longer serves it.
 *
 * `site/index.html` is the only place a visitor is sent to the hosted web app.
 * When the deployment moved, the old host stayed in the markup and every
 * "[Open web app]" click went to a dead production URL. A link is not covered
 * by any typecheck, so the destination set is pinned here: the canonical
 * origin is the one documented in `docs/BETA.md` and
 * `docs/OAUTH-INTEGRATIONS.md`, and an unlisted host fails this test instead of
 * shipping.
 *
 * Release-asset honesty (no `releases/download/` URL, no checksum link) is
 * already asserted in `apps/control-plane/ui/src/desktop-downloads.test.ts`.
 * This file only adds the structural half: an anchor may not point at a
 * download-shaped path at all.
 */

import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { join } from "node:path";

const root = join(import.meta.dirname, "..", "..");
const sitePath = join(root, "site/index.html");

/** The public deployment origin documented for this project. */
const CANONICAL_ORIGIN = "https://nomo-vercel-services.vercel.app/";

/**
 * Every host the page is allowed to send a visitor to.
 *
 * `dawe583.github.io` is this static page's own canonical URL, not a
 * deployment. The rest are the two install prerequisites and the source
 * repository.
 */
const ALLOWED_HOSTS = new Set([
  "dawe583.github.io",
  "github.com",
  "nodejs.org",
  "pnpm.io",
  "nomo-vercel-services.vercel.app",
]);

const site = await readFile(sitePath, "utf8");

/** Every `<a>` destination on the page, in document order. */
const anchorHrefs = [...site.matchAll(/<a\b[^>]*?href="([^"]+)"/g)].map(
  (match) => match[1],
);

/** Every `href` attribute on the page, including `link` and preload tags. */
const allHrefs = [...site.matchAll(/href="([^"]+)"/g)].map(
  (match) => match[1],
);

function section(marker, end) {
  const start = site.indexOf(marker);
  assert.notEqual(start, -1, `page has no ${marker}`);
  const stop = site.indexOf(end, start);
  assert.notEqual(stop, -1, `page has no ${end} after ${marker}`);
  return site.slice(start, stop);
}

const nav = section("<nav", "</nav>");
const webCta = section('class="web-link"', "</section>");

function isAbsolute(href) {
  return /^https?:\/\//.test(href);
}

test("the obsolete deployment origins are gone", () => {
  assert.doesNotMatch(site, /void-tui\.vercel\.app/);
  assert.doesNotMatch(site, /void-neon-ten\.vercel\.app/);
});

test("the nav and the browser call to action use the canonical origin", () => {
  assert.match(nav, new RegExp(escapeRegExp(CANONICAL_ORIGIN)));
  assert.match(webCta, new RegExp(escapeRegExp(CANONICAL_ORIGIN)));
  assert.equal(
    allHrefs.filter((href) => href === CANONICAL_ORIGIN).length,
    2,
    "exactly the nav entry and the browser CTA should use the canonical origin",
  );
});

test("the dead [Website] nav entry is removed, not repointed", () => {
  assert.doesNotMatch(site, /\[Website\]/);
  const navHrefs = [...nav.matchAll(/href="([^"]+)"/g)].map(
    (match) => match[1],
  );
  assert.deepEqual(navHrefs, [
    "https://github.com/Dawe583/nomo",
    CANONICAL_ORIGIN,
  ]);
});

test("every destination on the page names a known host", () => {
  // A broken extraction would make the loop below vacuous, so the anchors the
  // page is known to carry are counted first.
  assert.ok(anchorHrefs.length >= 15, `only ${anchorHrefs.length} anchors`);

  for (const href of allHrefs) {
    if (!isAbsolute(href)) continue;
    const { hostname } = new URL(href);
    assert.ok(
      ALLOWED_HOSTS.has(hostname),
      `unexpected host in site/index.html: ${hostname} (${href})`,
    );
  }
});

test("no anchor points at a download asset or a checksum file", () => {
  for (const href of anchorHrefs) {
    assert.doesNotMatch(href, /\/releases\/download\//);
    assert.doesNotMatch(href, /SHA256SUMS/);
    // Installer formats only. The source ZIP is a real git archive, so a
    // blanket extension ban would reject a destination that works.
    assert.doesNotMatch(
      href,
      /\.(dmg|exe|msi|pkg|appimage|deb|rpm)$/i,
      `unpublished installer link: ${href}`,
    );
  }
});

function escapeRegExp(value) {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}
