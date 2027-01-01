#!/usr/bin/env node
/**
 * Gate smoke for the GitHub Packages staging script. The publish
 * workflow runs package-github-cli.mjs with zero test execution in
 * between, so a staging regression would otherwise surface only when an
 * operator publishes. This wrapper stages into a private temporary
 * directory - the packager refuses pre-existing output paths, so a fixed
 * one would break on the second run - and validates the shape the
 * publish step depends on, not just the exit code: manifest name and
 * version, the bin entry, the dist payload and the license file. Prints
 * one PASS line per validated artifact so the gate count means
 * something; exit nonzero with the failure named otherwise.
 */
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dirname, "../..");
const out = mkdtempSync(join(tmpdir(), "nomo-pack-gate-"));
rmSync(out, { recursive: true, force: true }); // the packager must create it

const run = spawnSync(
  process.execPath,
  ["scripts/src/package-github-cli.mjs", "--out", out],
  { cwd: root, encoding: "utf8" },
);
if (run.status !== 0) {
  console.error(`package staging failed: ${(run.stderr ?? run.stdout ?? "").trim().split("\n")[0]}`);
  process.exit(1);
}

let failures = 0;
function check(label, ok, detail) {
  if (ok) {
    console.log(`PASS: ${label}`);
  } else {
    console.error(`FAIL: ${label}${detail ? ` - ${detail}` : ""}`);
    failures += 1;
  }
}

const manifestPath = join(out, "package.json");
check("staged manifest exists", existsSync(manifestPath));
if (existsSync(manifestPath)) {
  const manifest = JSON.parse(readFileSync(manifestPath, "utf8"));
  check("manifest carries the publish name", manifest.name === "@dawe583/nomo", manifest.name);
  check("manifest carries a version", typeof manifest.version === "string" && manifest.version.length > 0);
  const bin = manifest.bin;
  const binPath = typeof bin === "string" ? bin : bin?.nomo;
  check(
    "bin entry resolves inside the stage",
    typeof binPath === "string" && existsSync(join(out, binPath)),
    binPath,
  );
}
check("dist payload exists", existsSync(join(out, "dist")) && statSync(join(out, "dist")).isDirectory());
check("license file exists", existsSync(join(out, "LICENSE")));

rmSync(out, { recursive: true, force: true });
process.exit(failures === 0 ? 0 : 1);
