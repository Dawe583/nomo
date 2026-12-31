#!/usr/bin/env node
/**
 * Stage the standalone NOMO CLI and terminal UI for a GitHub release.
 *
 * Usage: node scripts/src/package-release.mjs --out <new-directory>
 *
 * Takes the GitHub Packages staging, leaves out closed files, and adds the policy
 * packs, NOTICE and the prebuilt terminal clients from --native <dir>.
 */

import { copyFileSync, cpSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { prepareGitHubCli } from "./package-github-cli.mjs";

const root = fileURLToPath(new URL("../..", import.meta.url));
const packageName = "nomo-cli";

const [flag, outDir, nativeFlag, nativeDir] = process.argv.slice(2);
process.env.NOMO_PUBLIC_RELEASE = "1";
if (flag !== "--out" || !outDir || nativeFlag !== "--native" || !nativeDir) {
  console.error("usage: node scripts/src/package-release.mjs --out <new-directory> --native <dir>");
  process.exit(2);
}

await prepareGitHubCli({ outDir });
const destination = resolve(root, outDir);
const manifestPath = join(destination, "package.json");
const manifest = JSON.parse(readFileSync(manifestPath, "utf8"));

manifest.name = packageName;
manifest.description =
  "Check MCP tool calls before they reach your systems: allow, hold or deny, with a signed ledger.";
manifest.keywords = ["mcp", "ai-agents", "ai-safety", "approval", "audit", "ledger", "cli"];
manifest.homepage = "https://nomo.dsak.tech";
manifest.files = [...manifest.files, "NOTICE", "packs/", "native/"];
delete manifest.publishConfig;
manifest.private = true;

writeFileSync(manifestPath, `${JSON.stringify(manifest, null, 2)}\n`);
copyFileSync(join(root, "packages/cli/README.npm.md"), join(destination, "README.md"));
copyFileSync(join(root, "NOTICE"), join(destination, "NOTICE"));
console.log(`prepared ${manifest.name}@${manifest.version} at ${destination}`);
// loadPack resolves "../packs/" from the bundled module, which is the package root.
cpSync(join(root, "packages/policy/packs"), join(destination, "packs"), {
  recursive: true,
  filter: (source) => !source.endsWith(".ts"),
});
cpSync(resolve(nativeDir), join(destination, "native"), { recursive: true });
