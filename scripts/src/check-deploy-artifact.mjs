#!/usr/bin/env node
/**
 * Gate the deployment artifact chain end to end: nitro build plus the
 * static output validation. The vite half of the deploy chain already
 * gates as the web-build suite; this suite covers the part that only
 * the release pipeline used to exercise - the serverless bundle and the
 * shape the upload depends on. Cheap (seconds), deterministic, offline.
 *
 * The count signal is the checker's own success line, which carries the
 * frontend asset count, so the gate number is the artifact's real shape
 * and a silent regression in asset emission moves it visibly.
 */
import { spawnSync } from "node:child_process";

const steps = [
  ["npx", ["nitro", "build"]],
  ["node", ["scripts/src/check-cloud-build.mjs"]],
];
for (const [cmd, args] of steps) {
  const run = spawnSync(cmd, args, { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });
  if (run.status !== 0) {
    const detail = (run.stderr ?? run.stdout ?? "").trim().split("\n");
    console.error(`deploy artifact step failed (${cmd} ${args.join(" ")}): ${detail[0] ?? "no output"}`);
    process.exit(1);
  }
  // Forward the checker's verdict line; nitro's own noise stays out of
  // the gate transcript, but its failure output above does not.
  if (cmd === "node") process.stdout.write(run.stdout ?? "");
}
