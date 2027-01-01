import test from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { tmpdir } from "node:os";
import { mkdtempSync, rmSync, truncateSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

/**
 * The verifier's own suite, kept out of the published tarball by the `files`
 * field. It exists because the release runner requires every package to report a
 * non-zero test count, and the selftest alone emits plain lines rather than TAP.
 * The assertions here are deliberately thin: the real coverage is the selftest,
 * and duplicating it would be a second implementation of the thing this package
 * exists to keep independent.
 */

const here = dirname(fileURLToPath(import.meta.url));
const script = join(here, "verify-ledger.mjs");

test("the selftest proves roundtrip, tamper refusal and wrong key refusal", () => {
  const out = execFileSync(process.execPath, [script, "--selftest"], {
    encoding: "utf8",
  });
  assert.match(out, /SELFTEST PASS roundtrip: 3 entries/);
  assert.match(out, /SELFTEST PASS tamper refused/);
  assert.match(out, /SELFTEST PASS wrong key refused/);
  assert.match(out, /SELFTEST PASS integrity-only/);
  assert.match(out, /SELFTEST PASS attestation/);
});

test("invocation with no bundle prints usage rather than crashing", () => {
  let stderr = "";
  let code = 0;
  try {
    execFileSync(process.execPath, [script], {
      encoding: "utf8",
      stdio: "pipe",
    });
  } catch (error) {
    code = error.status;
    stderr = error.stderr ?? "";
  }
  assert.notEqual(code, 0, "an empty invocation must not exit zero");
  assert.match(stderr, /Usage: nomo-verify/);
});

test("the package imports nothing that would need installing", () => {
  // A verifier that pulls in a dependency tree inherits that tree's supply chain,
  // which is the thing an independent audit is supposed to be free of.
  const source = execFileSync(
    process.execPath,
    [
      "-e",
      "process.stdout.write(require('node:fs').readFileSync(process.argv[1],'utf8'))",
      script,
    ],
    { encoding: "utf8" },
  );
  const specifiers = [...source.matchAll(/from\s+["']([^"']+)["']/g)].map(
    (match) => match[1],
  );
  for (const specifier of specifiers) {
    assert.ok(
      specifier.startsWith("node:"),
      `${specifier} is not a Node built-in, so this file is no longer self contained`,
    );
  }
});

/**
 * A third party runs this file to check an export without trusting us, so the
 * failure text is part of what it is for. Every way the argument can fail to
 * name a bundle gets its own sentence: the case that produced `cannot read
 * bundle <dir>` for a readable, empty directory is the one an audit script is
 * most likely to meet first.
 */
const invoke = (args, options = {}) => {
  let stdout = "";
  let stderr = "";
  let status = 0;
  try {
    stdout = execFileSync(process.execPath, [script, ...args], {
      encoding: "utf8",
      stdio: "pipe",
      ...options,
    });
  } catch (error) {
    status = error.status;
    stdout = error.stdout ?? "";
    stderr = error.stderr ?? "";
  }
  return { stdout, stderr, status };
};

const scratchDir = () =>
  mkdtempSync(join(tmpdir(), "nomo-verify-args-"));

test("an empty directory is answered as an empty directory", (t) => {
  const dir = scratchDir();
  t.after(() => rmSync(dir, { recursive: true, force: true }));

  const result = invoke(["--dir", dir]);

  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /is an empty directory/);
  assert.doesNotMatch(result.stderr, /cannot read bundle/);
  assert.doesNotMatch(result.stderr, /ENOENT/);
});

test("a path that does not exist is a different sentence from an empty directory", (t) => {
  const dir = scratchDir();
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const missing = join(dir, "export.jsonl");

  const absent = invoke([missing]);
  const empty = invoke([dir]);

  assert.notEqual(absent.status, 0);
  assert.match(absent.stderr, /does not exist/);
  assert.doesNotMatch(absent.stderr, /is an empty directory/);
  assert.notEqual(absent.stderr, empty.stderr);
});

test("a malformed bundle is answered as malformed, not as a missing path", (t) => {
  const dir = scratchDir();
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const bundle = join(dir, "export.jsonl");
  writeFileSync(bundle, "{ this is not json\n");

  const result = invoke([bundle]);

  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /ledger line 1 is not JSON/);
  assert.doesNotMatch(result.stderr, /does not exist|is an empty directory/);
});

test("a directory holding one bundle is read, and the file read is echoed", (t) => {
  const dir = scratchDir();
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  // An empty file is a bundle with no entries: that is a verdict about content,
  // and it must not be confused with a verdict about the argument.
  writeFileSync(join(dir, "export.jsonl"), "");

  const result = invoke(["--dir", dir]);

  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /bundle holds no entries/);
  assert.doesNotMatch(result.stderr, /is an empty directory|does not exist/);
});

test("a directory holding several bundles refuses to guess which one was meant", (t) => {
  const dir = scratchDir();
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  writeFileSync(join(dir, "a.jsonl"), "");
  writeFileSync(join(dir, "b.jsonl"), "");

  const result = invoke(["--dir", dir]);

  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /holds 2 bundles \(a\.jsonl, b\.jsonl\)/);
});

test("a bundle over the byte limit is refused", (t) => {
  const dir = scratchDir();
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const bundle = join(dir, "large.jsonl");
  writeFileSync(bundle, "");
  truncateSync(bundle, 64 * 1024 * 1024 + 1);

  const result = invoke([bundle]);

  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /bundle exceeds the 67108864 byte read limit/);
});

test("a FIFO bundle is refused without waiting for data", (t) => {
  if (process.platform === "win32") {
    t.skip("mkfifo is a POSIX utility");
    return;
  }
  const dir = scratchDir();
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const fifo = join(dir, "pipe.jsonl");
  execFileSync("mkfifo", [fifo]);

  const result = invoke([fifo], { timeout: 1000 });

  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /not a regular file/);
});

import { generateKeyPairSync } from "node:crypto";
import {
  jsonlStore,
  keyProviderFromPkcs8,
  verifyLedgerFile,
  attestLedger,
} from "../ledger/src/index.ts";

async function makeSignedBundle(dir, workspace = "parity-ws") {
  const { privateKey, publicKey } = generateKeyPairSync("ed25519");
  const pkcs8 = privateKey.export({ format: "der", type: "pkcs8" });
  const spki = new Uint8Array(publicKey.export({ format: "der", type: "spki" }));
  const spkiB64 = Buffer.from(spki).toString("base64");
  const signer = keyProviderFromPkcs8(pkcs8);
  const keyId = await signer.currentKeyId();
  const store = jsonlStore(signer, { dir });
  const entries = [];
  for (let i = 0; i < 3; i += 1) {
    entries.push(
      await store.append({
        workspace,
        at: `2026-12-30T16:00:0${i}Z`,
        tool: "void_workspace_write",
        klass: "r1",
        decision: "execute:completed",
        count: i + 1,
      }),
    );
  }
  return {
    bundlePath: join(dir, `${workspace}.jsonl`),
    entries,
    signer,
    spki,
    spkiB64,
    keyId,
  };
}

async function bothVerifiersAgree(bundlePath, spki, spkiB64) {
  let mainOk = false;
  try {
    const res = await verifyLedgerFile(bundlePath, { publicKey: spki });
    mainOk = res.ok;
  } catch {
    mainOk = false;
  }
  const offline = invoke([bundlePath, "--public-key", spkiB64]);
  const offlineOk = offline.status === 0;
  return { mainOk, offlineOk, offline };
}

test("differential parity: valid bundle is accepted by both @nomo/ledger and @nomo/verifier", async (t) => {
  const dir = scratchDir();
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const { bundlePath, spki, spkiB64 } = await makeSignedBundle(dir);

  const { mainOk, offlineOk, offline } = await bothVerifiersAgree(bundlePath, spki, spkiB64);
  assert.equal(mainOk, true);
  assert.equal(offlineOk, true, offline.stderr);
  assert.match(offline.stdout, /VERIFIED 3 entries/);
});

test("differential parity: duplicate JSON keys (top-level and nested) are rejected by both verifiers", async (t) => {
  const dir = scratchDir();
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const { entries, spki, spkiB64 } = await makeSignedBundle(dir);

  const topDup = join(dir, "dup-top.jsonl");
  const line0 = JSON.stringify(entries[0]);
  writeFileSync(
    topDup,
    line0.replace('"seq":1,', '"seq":1,"seq":1,') + "\n",
  );
  const topRes = await bothVerifiersAgree(topDup, spki, spkiB64);
  assert.equal(topRes.mainOk, false);
  assert.equal(topRes.offlineOk, false);
  assert.match(topRes.offline.stderr, /duplicate object keys/);

  const nestedDup = join(dir, "dup-nested.jsonl");
  writeFileSync(
    nestedDup,
    line0.replace('"count":1', '"count":1,"count":999') + "\n",
  );
  const nestedRes = await bothVerifiersAgree(nestedDup, spki, spkiB64);
  assert.equal(nestedRes.mainOk, false);
  assert.equal(nestedRes.offlineOk, false);
  assert.match(nestedRes.offline.stderr, /duplicate object keys/);
});

test("differential parity: non-canonical number lexemes are rejected by both verifiers", async (t) => {
  const dir = scratchDir();
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const { entries, spki, spkiB64 } = await makeSignedBundle(dir);

  const nonCanon = join(dir, "noncanon-num.jsonl");
  const line0 = JSON.stringify(entries[0]);
  writeFileSync(
    nonCanon,
    line0.replace('"count":1', '"count":1.0') + "\n",
  );
  const res = await bothVerifiersAgree(nonCanon, spki, spkiB64);
  assert.equal(res.mainOk, false);
  assert.equal(res.offlineOk, false);
  assert.match(res.offline.stderr, /non-canonical or lossy number/);
});

test("differential parity: invalid UTF-8 bytes are rejected by both verifiers", async (t) => {
  const dir = scratchDir();
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const { entries, spki, spkiB64 } = await makeSignedBundle(dir);

  const badUtf8 = join(dir, "bad-utf8.jsonl");
  const line0 = JSON.stringify(entries[0]);
  writeFileSync(
    badUtf8,
    Buffer.concat([Buffer.from(line0 + "\n", "utf8"), Buffer.from([0xff, 0xfe, 0x0a])]),
  );
  const res = await bothVerifiersAgree(badUtf8, spki, spkiB64);
  assert.equal(res.mainOk, false);
  assert.equal(res.offlineOk, false);
  assert.match(res.offline.stderr, /not valid UTF-8/);
});

test("--key-id is enforced against entries and attestations, and missing value is refused", async (t) => {
  const dir = scratchDir();
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const { bundlePath, entries, signer, spkiB64, keyId } = await makeSignedBundle(dir);

  const match = invoke([bundlePath, "--public-key", spkiB64, "--key-id", keyId]);
  assert.equal(match.status, 0, match.stderr);

  const mismatch = invoke([bundlePath, "--public-key", spkiB64, "--key-id", "dev-ed25519:wrong"]);
  assert.notEqual(mismatch.status, 0);
  assert.match(mismatch.stderr, /does not match expected --key-id/);

  const missingVal = invoke([bundlePath, "--public-key", spkiB64, "--key-id"]);
  assert.equal(missingVal.status, 2);
  assert.match(missingVal.stderr, /missing value for --key-id/);

  // Flag before positional bundle path also works now
  const reorderedArgs = invoke(["--public-key", spkiB64, "--key-id", keyId, bundlePath]);
  assert.equal(reorderedArgs.status, 0, reorderedArgs.stderr);

  // Attestation roundtrip & --key-id enforcement & duplicate key rejection
  const attestation = await attestLedger(dir, "parity-ws", signer);
  const attPath = join(dir, "attestation.json");
  writeFileSync(attPath, JSON.stringify(attestation));

  const attOk = invoke([bundlePath, "--public-key", spkiB64, "--key-id", keyId, "--attestation", attPath]);
  assert.equal(attOk.status, 0, attOk.stderr);
  assert.match(attOk.stdout, /ATTESTED 3 entries/);

  const attDupPath = join(dir, "attestation-dup.json");
  writeFileSync(
    attDupPath,
    JSON.stringify(attestation).replace('"entriesCount":3', '"entriesCount":3,"entriesCount":3'),
  );
  const attDup = invoke([bundlePath, "--public-key", spkiB64, "--attestation", attDupPath]);
  assert.notEqual(attDup.status, 0);
  assert.match(attDup.stderr, /duplicate object keys/);
});
