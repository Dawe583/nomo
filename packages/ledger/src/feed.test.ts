import test, { describe } from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { devKeyProvider } from "./sign.ts";
import { jsonlStore } from "./store.ts";
import { readLedgerFeed, watchLedgerFeed, type FeedClock } from "./feed.ts";

const workspace = "feed-ws";

type FeedBody = {
  readonly workspace: string;
  readonly at: string;
  readonly tool: string;
  readonly klass: string;
  readonly decision: string;
  readonly argsDigest: string;
  readonly approvalMs?: number;
  readonly args?: Readonly<Record<string, unknown>>;
  readonly payload?: string;
};

async function seedLedger(count = 2): Promise<{ readonly file: string; readonly dir: string }> {
  const dir = await mkdtemp(join(tmpdir(), "nomo-feed-"));
  const signer = await devKeyProvider({ dir: join(dir, "keys"), env: {} });
  const store = jsonlStore(signer, { dir });
  for (let index = 1; index <= count; index += 1) {
    const body: FeedBody = {
      workspace,
      at: `2026-09-0${index}T00:00:00.000Z`,
      tool: `postgres.row.update.${index}`,
      klass: index === 1 ? "r1" : "r3",
      decision: index === 1 ? "allow:resolved" : "deny:resolved",
      argsDigest: `${index}`.repeat(64),
      args: { secret: "not for feed" },
      payload: "not for feed",
    };
    await store.append(body);
  }
  return { file: join(dir, `${workspace}.jsonl`), dir };
}

describe("readLedgerFeed", () => {
  test("returns the public feed shape without payloads or arguments", async () => {
    const { file } = await seedLedger();
    const page = await readLedgerFeed(file);
    assert.equal(page.verified, true);
    assert.equal(page.records.length, 2);
    // The exact list is the point of this check: the feed publishes digests
    // and metadata, never an argument or a payload. `keyId` is the public key
    // identifier the stored entry already carries, published so an appender
    // can tell whether it is signing under the key that wrote the chain.
    assert.deepEqual(Object.keys(page.records[0]!).sort(), [
      "argsDigest",
      "at",
      "decision",
      "digest",
      "keyId",
      "klass",
      "prevDigest",
      "seq",
      "tool",
    ].sort());
    assert.equal("args" in page.records[0]!, false);
    assert.equal("payload" in page.records[0]!, false);
    assert.equal(page.head, page.records[1]!.digest);
  });

  test("projects measured operator latency without opening the payload boundary", async () => {
    const { file, dir } = await seedLedger(1);
    const signer = await devKeyProvider({ dir: join(dir, "keys"), env: {} });
    await jsonlStore(signer, { dir }).append({
      workspace,
      at: "2026-09-03T00:00:00.000Z",
      tool: "postgres.row.update.3",
      klass: "r3",
      decision: "hold:approved",
      argsDigest: "3".repeat(64),
      approvalMs: 42,
      args: { secret: "not for feed" },
    });
    const page = await readLedgerFeed(file);
    const held = page.records.find((record) => record.decision === "hold:approved");
    assert.equal(held?.approvalMs, 42);
    assert.equal("args" in held!, false);
  });

  test("filters after seq only after verifying the full chain", async () => {
    const { file } = await seedLedger(3);
    const page = await readLedgerFeed(file, { afterSeq: 1 });
    assert.deepEqual(page.records.map((record) => record.seq), [2, 3]);
  });

  test("fails on a broken chain instead of returning partial data", async () => {
    const { file } = await seedLedger(2);
    const lines = (await readFile(file, "utf8")).trim().split("\n");
    const first = JSON.parse(lines[0]!) as { body: { tool: string } };
    first.body.tool = "tampered.tool";
    lines[0] = JSON.stringify(first);
    await writeFile(file, `${lines.join("\n")}\n`);
    await assert.rejects(() => readLedgerFeed(file), /body does not match digest/);
  });
});

describe("watchLedgerFeed", () => {
  test("emits the full verified page when the head changes", async () => {
    const { file, dir } = await seedLedger(1);
    const callbacks: Array<() => void> = [];
    const clock: FeedClock = {
      setInterval(callback) {
        callbacks.push(callback);
        return callback;
      },
      clearInterval() {},
    };
    const pages: unknown[] = [];
    const watcher = watchLedgerFeed(file, (page) => pages.push(page), { clock, pollMs: 1 });
    callbacks[0]!();
    await new Promise((resolve) => setImmediate(resolve));
    const signer = await devKeyProvider({ dir: join(dir, "keys"), env: {} });
    await jsonlStore(signer, { dir }).append({
      workspace,
      at: "2026-09-03T00:00:00.000Z",
      tool: "postgres.row.delete",
      klass: "r3",
      decision: "hold:denied",
      argsDigest: "a".repeat(64),
    });
    // Poll the observable result rather than assuming fixed disk latency.
    const deadline = Date.now() + 5000;
    while ((pages.at(-1) as { records: unknown[] } | undefined)?.records.length !== 2 && Date.now() < deadline) {
      callbacks[0]!();
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    watcher.close();
    assert.equal((pages[pages.length - 1] as { records: readonly unknown[] }).records.length, 2);
  });

  test("a rejecting read reports through onError and the watch survives", async () => {
    const { file, dir } = await seedLedger(1);
    const callbacks: Array<() => void> = [];
    const clock: FeedClock = {
      setInterval(callback) {
        callbacks.push(callback);
        return callback;
      },
      clearInterval() {},
    };
    const pages: unknown[] = [];
    const errors: string[] = [];
    const watcher = watchLedgerFeed(file, (page) => pages.push(page), {
      clock,
      pollMs: 1,
      onError: (error) => errors.push(error instanceof Error ? error.message : String(error)),
    });
    const firstDeadline = Date.now() + 5000;
    while (pages.length < 1 && Date.now() < firstDeadline) {
      callbacks[0]!();
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    assert.equal(pages.length, 1);
    // Corrupt the ledger mid-watch: the failure must reach onError rather
    // than become an unhandled rejection, and the watch must keep polling.
    await writeFile(file, "this is not a ledger line\n");
    const corruptDeadline = Date.now() + 5000;
    while (errors.length === 0 && Date.now() < corruptDeadline) {
      callbacks[0]!();
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    assert.equal(errors.length > 0, true, "expected the corrupt read to reach onError");
    assert.equal(pages.length, 1, "a failed read must not emit a page");
    // Restore a valid ledger: the next successful read resumes the feed.
    await rm(file, { force: true });
    const signer = await devKeyProvider({ dir: join(dir, "keys"), env: {} });
    await jsonlStore(signer, { dir }).append({
      workspace,
      at: "2026-09-03T00:00:01.000Z",
      tool: "postgres.row.insert",
      klass: "r3",
      decision: "hold:denied",
      argsDigest: "b".repeat(64),
    });
    const healDeadline = Date.now() + 5000;
    while (pages.length < 2 && Date.now() < healDeadline) {
      callbacks[0]!();
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    watcher.close();
    assert.equal(pages.length, 2, "the watch resumes after the ledger reads cleanly again");
  });
});
