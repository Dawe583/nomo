import { test } from "node:test";
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
import { hostname, tmpdir } from "node:os";
import { join } from "node:path";

import { withFileLock } from "./file-lock.ts";

test("processes appending to one workspace keep one chain", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "nomo-two-writers-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const url = (name: string) => JSON.stringify(new URL(name, import.meta.url).href);
  const script = `
    import { jsonlStore } from ${url("./store.ts")};
    import { devKeyProvider } from ${url("./sign.ts")};
    const dir = process.env.DIR;
    const store = jsonlStore(await devKeyProvider({ dir: dir + "/keys", env: {} }), { dir: dir + "/ledger" });
    for (let i = 0; i < Number(process.env.COUNT); i++)
      await store.append({ workspace: "shared", tool: "t", decision: "allow", n: process.env.NAME + i });
  `;
  const writer = (name: string, count: number) =>
    new Promise<number | null>((done) => {
      spawn(process.execPath, ["--input-type=module", "-e", script], {
        env: { ...process.env, DIR: dir, NAME: name, COUNT: String(count) },
        stdio: "inherit",
      }).on("exit", done);
    });

  // One append first, so the writers share a key instead of racing to mint it.
  assert.equal(await writer("seed", 1), 0);
  assert.deepEqual(await Promise.all([writer("a", 30), writer("b", 30), writer("c", 30)]), [0, 0, 0]);

  const entries = (await readFile(join(dir, "ledger", "shared.jsonl"), "utf8"))
    .trim().split("\n").map((line) => JSON.parse(line) as { seq: number; hash: string; prev_hash: string });
  assert.equal(entries.length, 91);
  entries.forEach((entry, index) => {
    assert.equal(entry.seq, index + 1);
    if (index > 0) assert.equal(entry.prev_hash, entries[index - 1]!.hash);
  });
  assert.deepEqual(await readdir(join(dir, "ledger")), ["shared.jsonl"]);
});

test("a dead owner's lock is broken, a live or foreign one is not", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "nomo-lock-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const path = join(dir, "w.lock");
  const dead = spawnSync(process.execPath, ["-e", ""]).pid;

  await writeFile(path, `${hostname()}\n${dead}\nold`);
  assert.equal(await withFileLock(path, async () => "ran", 2_000), "ran");
  assert.deepEqual(await readdir(dir), []);

  for (const owner of [`${hostname()}\n${process.pid}\nlive`, `elsewhere.invalid\n${dead}\nforeign`, ""]) {
    await writeFile(path, owner);
    await assert.rejects(() => withFileLock(path, async () => "ran", 50), /locked by another process/);
    assert.equal(await readFile(path, "utf8"), owner);
  }
});

test("the wait limit counts one holder, not the whole queue", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "nomo-lock-queue-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const path = join(dir, "w.lock");
  // A live owner hands the lock on every 100 ms for longer than the limit.
  await writeFile(path, `${hostname()}\n${process.pid}\n0`);
  const waiter = withFileLock(path, async () => "ran", 1_000);
  for (let turn = 1; turn <= 15; turn += 1) {
    await new Promise((done) => setTimeout(done, 100));
    await writeFile(path, `${hostname()}\n${process.pid}\n${turn}`);
  }
  await rm(path);
  assert.equal(await waiter, "ran");
});
