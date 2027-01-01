#!/usr/bin/env node
/**
 * The nomo binary.
 *
 * A thin entry point on purpose. `--help` is answered from argv.ts, which
 * imports nothing, and `--version` from the shared version reader, which
 * imports only node:fs, so neither path loads the command surface and neither
 * prints node's SQLite experimental warning. The dispatch is imported only once
 * a real command is named.
 */

import "./silence-experimental-warning.mjs";

import {
  commandHelp,
  helpText,
  parseInvocation,
  withDefaultTui,
} from "../src/argv.ts";

let rawArgv = process.argv.slice(2);
// `nomo help`, `nomo help <command>` and `nomo version` are what a new user types.
if (rawArgv[0] === "help")
  rawArgv = rawArgv[1] ? [rawArgv[1], "--help"] : ["--help"];
else if (rawArgv[0] === "version" && rawArgv.length === 1)
  rawArgv = ["--version"];
const argv = withDefaultTui(rawArgv);

const flag = rawArgv.length === 1 ? rawArgv[0] : undefined;

if (flag === "--help" || flag === "-h") {
  console.log(helpText());
  process.exit(0);
}

const usage = commandHelp(rawArgv);
if (usage !== undefined) {
  console.log(usage);
  process.exit(0);
}

if (flag === "--version" || flag === "-v") {
  // Imported rather than imported statically, so the entry chunk still imports
  // nothing but Node builtins: a version request must not pull the command
  // graph, and its SQLite engine, into the process.
  const { packageVersion } = await import("../src/package-version.ts");
  try {
    console.log(`nomo ${packageVersion()}`);
  } catch (error) {
    console.error(error instanceof Error ? error.message : String(error));
    process.exit(1);
  }
  process.exit(0);
}

const parsed = parseInvocation(argv);
if (!parsed.ok) {
  console.error(parsed.reason);
  process.exit(2);
}

// Older Node fails later with an unrelated-looking error, so say it here.
// `doctor` still runs: reporting this is its job.
const nodeMajor = Number(process.versions.node.split(".")[0]);
if (nodeMajor < 24 && parsed.command !== "doctor") {
  console.error(
    `nomo needs Node 24 or newer, this is Node ${process.versions.node}. Update Node, then run nomo again.`,
  );
  process.exit(1);
}

// One normalization, before anything is dispatched. Commands read `NOMO_*`
// only, so a machine configured before the rename under `VOID_*` behaves the
// same without each call site re-implementing the fallback.
const asTyped = { ...process.env };

try {
  const { normalizeOwnedEnv } = await import("../src/env-keys.ts");
  const normalized = normalizeOwnedEnv();
  if (normalized !== process.env) Object.assign(process.env, normalized);
  const { runCommand } = await import("../src/dispatch.ts");
  // Assign exitCode, never process.exit(). A forced exit truncates a stdout
  // write that has not drained yet, which silently swallowed the first JSON-RPC
  // response of `nomo recovery serve` and killed the MCP host handshake.
  // `nomo config` prints which spelling of a setting is in force, and after the
  // normalization above every setting looks current. It is handed the
  // environment as the operator typed it, so the report names `VOID_*` when
  // `VOID_*` is what is actually running.
  process.exitCode = await runCommand(parsed, { rawEnv: asTyped });
} catch (error) {
  console.error(error instanceof Error ? error.message : String(error));
  process.exitCode = 1;
}
