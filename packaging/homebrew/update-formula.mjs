#!/usr/bin/env node
// Fill the draft Homebrew formula from a local release SHA256SUMS file.
// Local file edits only: no downloads, git operations or publishing.
import { chmodSync, readFileSync, renameSync, rmSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const targets = [
  "aarch64-apple-darwin",
  "x86_64-apple-darwin",
  "aarch64-unknown-linux-gnu",
  "x86_64-unknown-linux-gnu",
];

export function renderFormula(formula, requestedVersion, sums) {
  const version = requestedVersion.startsWith("v") ? requestedVersion.slice(1) : requestedVersion;
  if (!/^\d+\.\d+\.\d+(-[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?$/.test(version)) {
    throw new Error("Invalid version: " + requestedVersion);
  }

  const entries = new Map();
  for (const line of sums.replace(/^\uFEFF/, "").split(/\r?\n/)) {
    if (!line.trim()) continue;
    const match = /^([0-9a-fA-F]{64}) [ *](\S+)$/.exec(line);
    if (!match) throw new Error("Invalid SHA256SUMS line: " + line);
    const [, hash, name] = match;
    if (entries.has(name)) throw new Error("Duplicate checksum for " + name);
    entries.set(name, hash.toLowerCase());
  }

  const hashes = new Map();
  for (const target of targets) {
    const asset = "nomo-" + version + "-" + target + ".tar.gz";
    if (!entries.has(asset)) throw new Error("SHA256SUMS has no entry for " + asset);
    hashes.set(target, entries.get(asset));
  }

  let seenVersion = 0;
  const seen = new Set();
  const lines = formula.split("\n");
  for (let i = 0; i < lines.length; i++) {
    const versionLine = /^(\s*)version "[^"]*"\s*$/.exec(lines[i]);
    if (versionLine) {
      lines[i] = versionLine[1] + 'version "' + version + '"';
      seenVersion++;
    }
    if (!/^\s*url "/.test(lines[i])) continue;
    const url = /^(\s*)url "https:\/\/github\.com\/Dawe583\/nomo\/releases\/download\/v[^/"]+\/nomo-.+\.tar\.gz"\s*$/.exec(lines[i]);
    if (!url) throw new Error("Unexpected formula URL: " + lines[i].trim());
    const target = targets.find((t) => lines[i].includes("-" + t + ".tar.gz\""));
    if (!target || seen.has(target)) throw new Error("Unexpected or duplicate platform URL: " + lines[i].trim());
    const hash = /^(\s*)sha256 "[^"]*"\s*$/.exec(lines[i + 1] || "");
    if (!hash) throw new Error("Missing sha256 after URL for " + target);
    const asset = "nomo-" + version + "-" + target + ".tar.gz";
    lines[i] = url[1] + 'url "https://github.com/Dawe583/nomo/releases/download/v' + version + "/" + asset + '"';
    lines[i + 1] = hash[1] + 'sha256 "' + hashes.get(target) + '"';
    seen.add(target);
  }
  if (seenVersion !== 1 || seen.size !== targets.length) {
    throw new Error("Formula must contain one version and all four platform URLs");
  }
  return lines.join("\n");
}

function main(args) {
  if (args.length === 1 && ["-h", "--help"].includes(args[0])) {
    console.log("Usage: node packaging/homebrew/update-formula.mjs <version> <SHA256SUMS> [formula]");
    return;
  }
  if (args.length < 2 || args.length > 3) {
    throw new Error("Usage: node packaging/homebrew/update-formula.mjs <version> <SHA256SUMS> [formula]");
  }
  const path = resolve(args[2] || join(here, "nomo-tui.rb"));
  const output = renderFormula(readFileSync(path, "utf8"), args[0], readFileSync(args[1], "utf8"));
  const temp = path + "." + process.pid + ".tmp";
  try {
    writeFileSync(temp, output, { flag: "wx" });
    chmodSync(temp, statSync(path).mode & 0o777);
    renameSync(temp, path);
  } finally {
    rmSync(temp, { force: true });
  }
  console.log("Updated " + path);
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    main(process.argv.slice(2));
  } catch (error) {
    console.error("error: " + error.message);
    process.exitCode = 1;
  }
}
