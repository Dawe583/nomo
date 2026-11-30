#!/usr/bin/env node
/**
 * Stage the standalone NOMO CLI package for GitHub Packages.
 *
 * Usage: node scripts/src/package-github-cli.mjs --out <new-directory>
 */

import {
  copyFileSync,
  existsSync,
  mkdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { isAbsolute, relative, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { buildBundle } from "./bundle-cli.mjs";

const root = fileURLToPath(new URL("../..", import.meta.url));
const packageName = "@dawe583/nomo";
const registry = "https://npm.pkg.github.com";
const usage =
  "usage: node scripts/src/package-github-cli.mjs --out <new-directory>";

function parseArgs(args) {
  let outDir;
  for (let index = 0; index < args.length; index += 1) {
    const arg = args[index];
    if (arg === "--help" || arg === "-h") return { help: true };
    if (arg === "--out" && !outDir && args[index + 1]) {
      outDir = args[index + 1];
      index += 1;
      continue;
    }
    throw new Error(`${usage}\ninvalid argument: ${arg}`);
  }
  if (!outDir) throw new Error(`${usage}\nmissing --out directory`);
  return { outDir };
}

function publishedManifest(source) {
  if (
    source.name !== "@nomo/cli" ||
    source.private !== true ||
    source.bin?.nomo !== "./dist/nomo.mjs"
  ) {
    throw new Error("the internal CLI manifest changed; review package staging");
  }

  return {
    name: packageName,
    version: source.version,
    description: source.description,
    license: source.license,
    keywords: source.keywords,
    type: source.type,
    bin: { nomo: "./dist/nomo.mjs" },
    files: ["dist/", "README.md", "LICENSE"],
    repository: source.repository,
    homepage: source.homepage,
    engines: source.engines,
    dependencies: source.dependencies,
    publishConfig: { registry },
  };
}

export async function prepareGitHubCli({ outDir } = {}) {
  if (!outDir) throw new Error("an output directory is required");
  const destination = resolve(root, outDir);
  const relativeDestination = relative(root, destination);
  if (
    relativeDestination === "" ||
    (!relativeDestination.startsWith(`..${sep}`) &&
      relativeDestination !== ".." &&
      !isAbsolute(relativeDestination))
  ) {
    throw new Error("choose an output directory outside the repository");
  }
  if (existsSync(destination))
    throw new Error(`output directory already exists: ${destination}`);

  mkdirSync(destination, { recursive: true });
  try {
    const source = JSON.parse(
      readFileSync(resolve(root, "packages/cli/package.json"), "utf8"),
    );
    const manifest = publishedManifest(source);
    if (Object.values(manifest.dependencies ?? {}).some((value) =>
      value.startsWith("workspace:"),
    )) {
      throw new Error("published dependencies cannot use workspace protocols");
    }

    await buildBundle({
      root,
      outDir: resolve(destination, "dist"),
      quiet: true,
    });
    copyFileSync(
      resolve(root, "packages/cli/README.md"),
      resolve(destination, "README.md"),
    );
    copyFileSync(resolve(root, "LICENSE"), resolve(destination, "LICENSE"));
    writeFileSync(
      resolve(destination, "package.json"),
      `${JSON.stringify(manifest, null, 2)}\n`,
    );

    console.log(`prepared ${packageName}@${manifest.version} at ${destination}`);
    return { directory: destination, manifest };
  } catch (error) {
    rmSync(destination, { recursive: true, force: true });
    throw error;
  }
}

if (process.argv[1] && import.meta.url === `file://${resolve(process.argv[1])}`) {
  try {
    const args = parseArgs(process.argv.slice(2));
    if (args.help) console.log(usage);
    else await prepareGitHubCli(args);
  } catch (error) {
    console.error(error instanceof Error ? error.message : String(error));
    process.exitCode = error instanceof Error ? 1 : 2;
  }
}
