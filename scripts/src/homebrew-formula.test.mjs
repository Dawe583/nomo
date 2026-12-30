import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import test from "node:test";
import { renderFormula } from "../../packaging/homebrew/update-formula.mjs";

const root = resolve(import.meta.dirname, "../..");
const draft = readFileSync(join(root, "packaging/homebrew/nomo-tui.rb"), "utf8");
const targets = [
  "aarch64-apple-darwin",
  "x86_64-apple-darwin",
  "aarch64-unknown-linux-gnu",
  "x86_64-unknown-linux-gnu",
];

function sums(version) {
  return targets.map((target, i) =>
    String(i + 1).repeat(64) + "  nomo-" + version + "-" + target + ".tar.gz\n"
  ).join("") + "a".repeat(64) + "  dawe583-nomo-" + version + ".tgz\n";
}

test("fills every platform and can update an already filled formula", () => {
  const first = renderFormula(draft, "v1.2.0", sums("1.2.0"));
  assert.match(first, /^  version "1\.2\.0"$/m);
  targets.forEach((target, i) => {
    const url = 'url "https://github.com/Dawe583/nomo/releases/download/v1.2.0/nomo-1.2.0-' + target + '.tar.gz"';
    assert.ok(first.includes(url + "\n"));
    const lines = first.split("\n");
    const index = lines.findIndex((line) => line.trim() === url);
    assert.equal(lines[index + 1].trim(), 'sha256 "' + String(i + 1).repeat(64) + '"');
  });
  assert.doesNotMatch(first, /vVERSION|SHA256_/);
  const second = renderFormula(first, "1.3.0-rc.1", sums("1.3.0-rc.1").replaceAll("  ", " *").replaceAll("\n", "\r\n"));
  assert.equal(second, renderFormula(draft, "1.3.0-rc.1", sums("1.3.0-rc.1")));
});

test("rejects missing, duplicate, invalid and wrong-version checksums", () => {
  const valid = sums("1.2.0");
  assert.throws(() => renderFormula(draft, "1.2.0", valid.split("\n").slice(1).join("\n")), /no entry/);
  assert.throws(() => renderFormula(draft, "1.2.0", valid + valid.split("\n")[0] + "\n"), /Duplicate/);
  assert.throws(() => renderFormula(draft, "1.2.0", "bad\n" + valid), /Invalid SHA256SUMS/);
  assert.throws(() => renderFormula(draft, "1.3.0", valid), /no entry/);
  assert.throws(() => renderFormula(draft, "../1.2.0", valid), /Invalid version/);
  assert.throws(() => renderFormula(draft.replace('version "VERSION"', ""), "1.2.0", valid), /Formula must/);
});

test("CLI leaves the formula unchanged when validation fails", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "nomo-homebrew-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const formula = join(dir, "nomo.rb");
  const checksums = join(dir, "SHA256SUMS");
  copyFileSync(join(root, "packaging/homebrew/nomo-tui.rb"), formula);
  const run = () => spawnSync(process.execPath, [
    join(root, "packaging/homebrew/update-formula.mjs"), "1.2.0", checksums, formula,
  ], { encoding: "utf8" });
  writeFileSync(checksums, "");
  assert.notEqual(run().status, 0);
  assert.equal(readFileSync(formula, "utf8"), draft);
  writeFileSync(checksums, sums("1.2.0"));
  const result = run();
  assert.equal(result.status, 0, result.stderr);
  assert.equal(readFileSync(formula, "utf8"), renderFormula(draft, "1.2.0", sums("1.2.0")));
});

test("tap formula keeps GNU Linux builds when musl checksums are also present", () => {
  assert.match(draft, /^class NomoTui < Formula$/m);
  const mixed = sums("1.2.0")
    + "b".repeat(64) + "  nomo-1.2.0-x86_64-unknown-linux-musl.tar.gz\n"
    + "c".repeat(64) + "  nomo-1.2.0-aarch64-unknown-linux-musl.tar.gz\n";
  const output = renderFormula(draft, "1.2.0", mixed);
  assert.equal(output, renderFormula(draft, "1.2.0", sums("1.2.0")));
  assert.doesNotMatch(output, /linux-musl/);
});
