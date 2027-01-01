import test from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { chmod, mkdtemp, mkdir, readFile, rm, stat, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { tmpdir } from "node:os";

import { devKeyProvider } from "./sign.ts";
import { jsonlStore } from "./store.ts";
import { readLedgerEntries, verifyChain, verifyLedgerFile } from "./verify.ts";
import { attestLedger, merkleDigest } from "./attest.ts";

test("unreadable ledger is not verified as an empty chain", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "nomo-security-ledger-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const key = await devKeyProvider({ dir: join(dir, "keys"), env: {} });
  const store = jsonlStore(key, { dir });
  await mkdir(join(dir, "blocked.jsonl"));
  await assert.rejects(store.verify("blocked"));
  await assert.rejects(store.head("blocked"));
});

test("a missing workspace can still start an empty ledger", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "nomo-security-ledger-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const key = await devKeyProvider({ dir: join(dir, "keys"), env: {} });
  const store = jsonlStore(key, { dir });
  assert.deepEqual(await store.verify("new"), { ok: true, checked: 0 });
  await store.append({ workspace: "new" });
  assert.deepEqual(await store.verify("new"), { ok: true, checked: 1 });
});

for (const umask of [0o022, 0o077] as const) {
  test(`a ledger file is owner-only under umask ${umask.toString(8)}`, async (t) => {
    if (process.platform === "win32") return;
    const dir = await mkdtemp(join(tmpdir(), "nomo-ledger-mode-"));
    t.after(() => rm(dir, { recursive: true, force: true }));
    const previous = process.umask(umask);
    t.after(() => {
      process.umask(previous);
    });
    const key = await devKeyProvider({ dir: join(dir, "keys"), env: {} });
    await jsonlStore(key, { dir }).append({ workspace: "mode" });
    const mode = (await stat(join(dir, "mode.jsonl"))).mode & 0o777;
    assert.equal(mode, 0o600);
    assert.equal((await stat(dir)).mode & 0o777, 0o700);
  });
}

test("a ledger file left broad by an earlier build is refused, not repaired", async (t) => {
  if (process.platform === "win32") return;
  const dir = await mkdtemp(join(tmpdir(), "nomo-ledger-broad-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const key = await devKeyProvider({ dir: join(dir, "keys"), env: {} });
  const file = join(dir, "broad.jsonl");
  await writeFile(file, "");
  await chmod(file, 0o644);
  // Repairing the mode would hide the exposure instead of reporting it: the
  // bytes were world-readable before this call, and an operator who never sees
  // a refusal has no way to learn that. The path to a clean ledger is to remove
  // or chmod it deliberately.
  await assert.rejects(
    () => jsonlStore(key, { dir }).append({ workspace: "broad" }),
    /permissions 0600/,
  );
  assert.equal((await stat(file)).mode & 0o777, 0o644);
});

test("unsigned workspace relabeling cannot change signed ledger ownership", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "nomo-security-ledger-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const key = await devKeyProvider({ dir: join(dir, "keys"), env: {} });
  const store = jsonlStore(key, { dir });
  const entry = await store.append({ workspace: "source" });
  const relabeled = { ...entry, workspace: "target" };
  const verified = await verifyChain([relabeled], { publicKey: (id) => key.publicKey(id) });
  assert.equal(verified.ok, false);
  await writeFile(join(dir, "target.jsonl"), `${JSON.stringify(relabeled)}\n`);
  await chmod(join(dir, "target.jsonl"), 0o600);
  assert.equal((await store.verify("target")).ok, false);
  await assert.rejects(attestLedger(dir, "target", key));
});

test("copying a valid ledger into another workspace cannot mint an attestation", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "nomo-security-ledger-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const key = await devKeyProvider({ dir: join(dir, "keys"), env: {} });
  const store = jsonlStore(key, { dir });
  const entry = await store.append({ workspace: "source" });
  await writeFile(join(dir, "target.jsonl"), `${JSON.stringify(entry)}\n`);
  await chmod(join(dir, "target.jsonl"), 0o600);
  assert.equal((await store.verify("target")).ok, false);
  await assert.rejects(attestLedger(dir, "target", key));
});

test("merkle digest retains entry order", async () => {
  const a = "a".repeat(64);
  const b = "b".repeat(64);
  assert.notEqual(await merkleDigest([a, b]), await merkleDigest([b, a]));
});

test("an oversized ledger line is refused instead of loading whole file", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "nomo-security-ledger-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const file = join(dir, "big.jsonl");
  await writeFile(file, `{"workspace":"big","seq":1,"body":"${"x".repeat(3 * 1024 * 1024)}"}\n`);
  await assert.rejects(
    readLedgerEntries(file, { maxBytes: 1024 * 1024 }),
    /exceeds the 1048576 byte read limit/,
  );
});

test("invalid ledger read limits fail before opening a path", async () => {
  await assert.rejects(
    readLedgerEntries("", { maxBytes: Number.NaN }),
    /ledger maxBytes must be a non-negative safe integer/,
  );
  await assert.rejects(
    readLedgerEntries("", { maxEntries: Number.POSITIVE_INFINITY }),
    /ledger maxEntries must be a non-negative safe integer/,
  );
});

test("a named pipe cannot bypass the ledger byte limit", async (t) => {
  if (process.platform === "win32") {
    t.skip("mkfifo is a POSIX utility");
    return;
  }
  const dir = await mkdtemp(join(tmpdir(), "nomo-security-ledger-pipe-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const file = join(dir, "pipe.jsonl");
  execFileSync("mkfifo", [file]);
  const entry = JSON.stringify({
    workspace: "pipe",
    seq: 1,
    body: { workspace: "pipe" },
    prev_hash: "0".repeat(64),
    hash: "1".repeat(64),
    key_id: "k",
    alg: "ed25519",
    signature: "ed25519:AA",
  });
  const read = readLedgerEntries(file, { maxBytes: 1 });
  const write = writeFile(file, `${entry}\n`).catch(() => undefined);

  await assert.rejects(read, /not a regular file/);
  await write;
});

test("a ledger with too many entries stops reading at the entry limit", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "nomo-security-ledger-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const file = join(dir, "many.jsonl");
  const entry = JSON.stringify({
    workspace: "many",
    seq: 1,
    body: { workspace: "many" },
    prev_hash: "0".repeat(64),
    hash: "1".repeat(64),
    key_id: "k",
    alg: "ed25519",
    signature: "ed25519:AA",
  });
  await writeFile(file, `${`${entry}\n`.repeat(11)}`);
  await assert.rejects(
    readLedgerEntries(file, { maxEntries: 10 }),
    /exceeds the 10 entry read limit/,
  );
});

test("an unterminated ledger tail refuses append instead of corrupting the file", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "nomo-security-ledger-tail-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const key = await devKeyProvider({ dir: join(dir, "keys"), env: {} });
  const store = jsonlStore(key, { dir });
  await store.append({ workspace: "tail" });
  const file = join(dir, "tail.jsonl");
  const truncated = (await readFile(file, "utf8")).slice(0, -1);
  await writeFile(file, truncated);

  await assert.rejects(
    store.append({ workspace: "tail" }),
    /does not end at a line boundary/,
  );
  assert.equal(await readFile(file, "utf8"), truncated);
});

test("a lossy JSON number cannot be edited under a valid signature", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "nomo-security-ledger-number-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const key = await devKeyProvider({ dir: join(dir, "keys"), env: {} });
  const store = jsonlStore(key, { dir });
  await store.append({
    workspace: "numbers",
    args: { account: 9007199254740992 },
  });
  const file = join(dir, "numbers.jsonl");
  const original = await readFile(file, "utf8");
  const mutated = original.replace("9007199254740992", "9007199254740993");
  assert.notEqual(mutated, original);
  await writeFile(file, mutated);

  await assert.rejects(
    verifyLedgerFile(file, { publicKey: (id) => key.publicKey(id) }),
    /non-canonical or lossy number/,
  );
  await assert.rejects(store.verify("numbers"), /non-canonical or lossy number/);
});

test("a duplicate JSON key cannot hide evidence under a valid signature", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "nomo-security-ledger-duplicate-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const key = await devKeyProvider({ dir: join(dir, "keys"), env: {} });
  const store = jsonlStore(key, { dir });
  await store.append({
    workspace: "duplicates",
    args: { account: 1 },
  });
  const file = join(dir, "duplicates.jsonl");
  const original = await readFile(file, "utf8");
  const mutated = original.replace(
    `"args":{"account":1}`,
    `"args":{"account":2,"account":1}`,
  );
  assert.notEqual(mutated, original);
  await writeFile(file, mutated);

  await assert.rejects(
    verifyLedgerFile(file, { publicKey: (id) => key.publicKey(id) }),
    /duplicate object keys/,
  );
  await assert.rejects(store.verify("duplicates"), /duplicate object keys/);
});

test("malformed UTF-8 cannot be edited under a valid signature", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "nomo-security-ledger-utf8-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const key = await devKeyProvider({ dir: join(dir, "keys"), env: {} });
  const store = jsonlStore(key, { dir });
  await store.append({ workspace: "utf8", args: { text: "�" } });
  const file = join(dir, "utf8.jsonl");
  const original = await readFile(file);
  const at = original.indexOf(Buffer.from("efbfbd", "hex"));
  assert.notEqual(at, -1);
  const mutated = Buffer.concat([
    original.subarray(0, at),
    Buffer.from("bf", "hex"),
    original.subarray(at + 3),
  ]);
  await writeFile(file, mutated);

  await assert.rejects(
    verifyLedgerFile(file, { publicKey: (id) => key.publicKey(id) }),
    /not valid UTF-8/,
  );
  await assert.rejects(store.verify("utf8"), /not valid UTF-8/);
});

test("non-round-tripping payload objects are refused before they can poison the chain", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "nomo-security-ledger-json-value-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const key = await devKeyProvider({ dir: join(dir, "keys"), env: {} });
  const store = jsonlStore(key, { dir });

  await assert.rejects(
    store.append({ workspace: "jsonvalues", args: { when: new Date(0) } }),
    /class instances do not round trip/,
  );
  const sparse = new Array(2);
  await assert.rejects(
    store.append({ workspace: "jsonvalues", args: { sparse } }),
    /sparse arrays do not round trip/,
  );
});

test("append signs under the exact key id the receipt records", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "nomo-security-ledger-keyid-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const inner = await devKeyProvider({ dir: join(dir, "keys"), env: {} });
  const keyId = await inner.currentKeyId();
  const requested: string[] = [];
  const store = jsonlStore({
    alg: inner.alg,
    currentKeyId: () => inner.currentKeyId(),
    sign: (input, keyId) => {
      if (keyId !== undefined) requested.push(keyId);
      return inner.sign(input, keyId);
    },
    publicKey: (id) => inner.publicKey(id),
  }, { dir });

  await store.append({ workspace: "keybinding" });

  assert.deepEqual(requested, [keyId]);
});
