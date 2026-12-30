import assert from "node:assert/strict";
import { generateKeyPairSync } from "node:crypto";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, it } from "node:test";

import {
  GENESIS_PREV,
  assertJsonEvidenceLexemes,
  canonicalJson,
  entryHash,
  jsonlStore,
  keyProviderFromPkcs8,
  readLedgerEntries,
  sha256Hex,
  verifyChain,
  verifyChainRecords,
  verifyLedgerFile,
  type JsonlEntry,
  type KeyProvider,
} from "./index.ts";

/**
 * Tiny deterministic PRNG (Mulberry32) so every property/fuzz case is
 * reproducible without external dependencies. Override with NOMO_FUZZ_SEED.
 */
function createRng(seed: number) {
  let state = seed >>> 0;
  const nextU32 = (): number => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0);
  };
  const next = (): number => nextU32() / 0x100000000;
  const int = (min: number, max: number): number =>
    min + (nextU32() % (max - min + 1));
  const bool = (p = 0.5): boolean => next() < p;
  const pick = <T>(items: readonly T[]): T => items[int(0, items.length - 1)]!;
  const shuffle = <T>(items: readonly T[]): T[] => {
    const out = items.slice();
    for (let i = out.length - 1; i > 0; i -= 1) {
      const j = int(0, i);
      const tmp = out[i]!;
      out[i] = out[j]!;
      out[j] = tmp;
    }
    return out;
  };
  return { nextU32, next, int, bool, pick, shuffle };
}

type Rng = ReturnType<typeof createRng>;

const BASE_SEED = (() => {
  const raw = process.env.NOMO_FUZZ_SEED;
  if (!raw) return 0x5eeda11d;
  const parsed = Number.parseInt(raw, 0);
  return Number.isFinite(parsed) ? parsed >>> 0 : 0x5eeda11d;
})();

const SAMPLE_CHARS = [
  "a", "b", "Z", "0", "9", "_", "-", "/", ".", " ", "\t", "\n", "\"", "\\",
  "é", "č", "ř", "ž", "Ω", "中", "🔐", "🚀",
];

function randomString(rng: Rng, maxLen = 18): string {
  const len = rng.int(0, maxLen);
  let out = "";
  for (let i = 0; i < len; i += 1) {
    out += rng.pick(SAMPLE_CHARS);
  }
  return out;
}

function randomJsonValue(rng: Rng, depth = 0): unknown {
  if (depth >= 4) {
    const leafKind = rng.int(0, 4);
    switch (leafKind) {
      case 0: return null;
      case 1: return rng.bool();
      case 2: return rng.int(-1_000_000, 1_000_000);
      case 3: return rng.bool(0.1) ? -0 : Number((rng.next() * 2000 - 1000).toFixed(4));
      default: return randomString(rng);
    }
  }
  const kind = rng.int(0, 6);
  switch (kind) {
    case 0: return null;
    case 1: return rng.bool();
    case 2: return rng.int(-1_000_000, 1_000_000);
    case 3: return rng.bool(0.15) ? -0 : Number((rng.next() * 2000 - 1000).toFixed(4));
    case 4: return randomString(rng);
    case 5: {
      const len = rng.int(0, 5);
      const arr: unknown[] = [];
      for (let i = 0; i < len; i += 1) arr.push(randomJsonValue(rng, depth + 1));
      return arr;
    }
    default: {
      const len = rng.int(0, 5);
      const obj: Record<string, unknown> = {};
      for (let i = 0; i < len; i += 1) {
        const key = rng.bool(0.7) ? `k${rng.int(0, 12)}` : randomString(rng, 8);
        obj[key] = randomJsonValue(rng, depth + 1);
      }
      return obj;
    }
  }
}

function permuteKeysDeep(rng: Rng, value: unknown): unknown {
  if (Array.isArray(value)) {
    return value.map((item) => permuteKeysDeep(rng, item));
  }
  if (value !== null && typeof value === "object") {
    const entries = rng.shuffle(Object.entries(value as Record<string, unknown>));
    const out: Record<string, unknown> = {};
    for (const [k, v] of entries) {
      out[k] = permuteKeysDeep(rng, v);
    }
    return out;
  }
  return value;
}

function makeEphemeralKeyProvider(): { signer: KeyProvider; spki: Uint8Array } {
  const { privateKey, publicKey } = generateKeyPairSync("ed25519");
  const pkcs8 = privateKey.export({ format: "der", type: "pkcs8" });
  const spki = new Uint8Array(publicKey.export({ format: "der", type: "spki" }));
  return { signer: keyProviderFromPkcs8(pkcs8), spki };
}

async function buildSignedChain(
  rng: Rng,
  workspace: string,
  count: number,
  signer: KeyProvider,
): Promise<{ entries: JsonlEntry[]; dir: string; path: string }> {
  const dir = await mkdtemp(join(tmpdir(), "nomo-fuzz-"));
  const store = jsonlStore(signer, { dir });
  const entries: JsonlEntry[] = [];
  for (let i = 0; i < count; i += 1) {
    const payload = {
      workspace,
      at: `2026-12-30T15:${String(Math.floor(i / 60)).padStart(2, "0")}:${String(i % 60).padStart(2, "0")}Z`,
      tool: rng.pick(["void_workspace_write", "void_shell", "void_patch", "nomo_guard"]),
      klass: rng.pick(["r0", "r1", "r2"]),
      decision: rng.pick(["execute:completed", "execute:denied", "approve:granted"]),
      meta: randomJsonValue(rng, 2),
      note: randomString(rng, 24),
    };
    entries.push(await store.append(payload));
  }
  return { entries, dir, path: join(dir, `${workspace}.jsonl`) };
}

type MutableEntry = { -readonly [K in keyof JsonlEntry]: JsonlEntry[K] };

function cloneEntries(entries: readonly JsonlEntry[]): MutableEntry[] {
  return structuredClone(entries) as MutableEntry[];
}

function flipHexChar(hex: string, index: number): string {
  const ch = hex[index]!;
  const next = ch === "0" ? "1" : "0";
  return hex.slice(0, index) + next + hex.slice(index + 1);
}

describe(`ledger property & fuzz baseline (seed=0x${BASE_SEED.toString(16)})`, () => {
  it("canonicalJson is deterministic across key permutations, idempotent on JSON round-trip, and passes evidence lexeme checks", async () => {
    const rng = createRng(BASE_SEED ^ 0x11111111);
    for (let i = 0; i < 200; i += 1) {
      const value = randomJsonValue(rng);
      const canon1 = canonicalJson(value);
      assertJsonEvidenceLexemes(canon1, `canonical sample #${i}`);

      const parsed = JSON.parse(canon1);
      const canon2 = canonicalJson(parsed);
      assert.equal(canon2, canon1, `idempotence failed on sample #${i}`);

      const permuted = permuteKeysDeep(rng, parsed);
      const canon3 = canonicalJson(permuted);
      assert.equal(canon3, canon1, `key permutation invariance failed on sample #${i}`);

      const h1 = await entryHash(parsed, GENESIS_PREV, sha256Hex);
      const h2 = await entryHash(permuted, GENESIS_PREV, sha256Hex);
      assert.equal(h1, h2, `entryHash differed under key permutation on sample #${i}`);
    }
  });

  it("canonicalJson rejects non-JSON and ambiguous values", () => {
    const circular: Record<string, unknown> = { a: 1 };
    circular.self = circular;
    const sparse: unknown[] = [];
    sparse[2] = "gap";
    class Custom {
      x = 1;
    }
    const invalidValues: unknown[] = [
      undefined,
      Number.NaN,
      Number.POSITIVE_INFINITY,
      Number.NEGATIVE_INFINITY,
      Symbol("s"),
      () => 1,
      1n,
      circular,
      sparse,
      new Custom(),
      new Date(),
      (() => {
        let deep: Record<string, unknown> = {};
        const root = deep;
        for (let i = 0; i < 1005; i += 1) {
          const next: Record<string, unknown> = {};
          deep.n = next;
          deep = next;
        }
        return root;
      })(),
    ];
    for (const bad of invalidValues) {
      assert.throws(() => canonicalJson(bad), TypeError);
    }
  });

  it("per-field mutation on every envelope and body field is caught by verifyChain and verifyChainRecords", async () => {
    const rng = createRng(BASE_SEED ^ 0x22222222);
    const { signer, spki } = makeEphemeralKeyProvider();
    const { entries, dir } = await buildSignedChain(rng, "fuzz-mutate", 8, signer);
    try {
      const baseline = await verifyChain(entries, { publicKey: spki });
      assert.equal(baseline.ok, true);
      assert.equal(baseline.checked, 8);

      const fields = [
        "seq",
        "workspace",
        "prev_hash",
        "hash",
        "key_id",
        "alg",
        "signature",
        "body.note",
        "body.extra",
        "body.remove",
      ] as const;

      for (let trial = 0; trial < 80; trial += 1) {
        const idx = rng.int(0, entries.length - 1);
        const field = fields[trial % fields.length]!;
        const mutated = cloneEntries(entries);
        const target = mutated[idx]!;
        const targetSeq = target.seq;

        switch (field) {
          case "seq":
            target.seq = target.seq + (rng.bool() ? 1 : -1);
            break;
          case "workspace":
            target.workspace = `${target.workspace}-tampered`;
            break;
          case "prev_hash":
            target.prev_hash = flipHexChar(target.prev_hash, rng.int(0, 63));
            break;
          case "hash":
            target.hash = flipHexChar(target.hash, rng.int(0, 63));
            break;
          case "key_id":
            target.key_id = `${target.key_id}x`;
            break;
          case "alg":
            (target as { alg: string }).alg = "ecdsa-p256-sha256";
            break;
          case "signature": {
            const [prefix, b64] = target.signature.split(":");
            assert.ok(prefix && b64);
            const raw = Buffer.from(b64, "base64");
            const byteIdx = rng.int(0, raw.length - 1);
            raw[byteIdx] = raw[byteIdx]! ^ (1 << rng.int(0, 7));
            target.signature = `${prefix}:${raw.toString("base64")}`;
            break;
          }
          case "body.note": {
            const body = target.body as Record<string, unknown>;
            body.note = `${String(body.note ?? "")}!`;
            break;
          }
          case "body.extra": {
            const body = target.body as Record<string, unknown>;
            body.__tamper = rng.int(1, 999);
            break;
          }
          case "body.remove": {
            const body = target.body as Record<string, unknown>;
            delete body.tool;
            break;
          }
        }

        const chainRes = await verifyChain(mutated, { publicKey: spki });
        assert.equal(
          chainRes.ok,
          false,
          `mutation of ${field} at seq ${targetSeq} (trial ${trial}) unexpectedly verified`,
        );

        assert.equal(
          chainRes.lines.some((line, lineIdx) => lineIdx > idx && line.ok),
          false,
          `verifyChain must not mark entries after tampered seq ${targetSeq} as ok`,
        );

        const recordRes = await verifyChainRecords(mutated, { publicKey: spki });
        assert.equal(recordRes.ok, false);
        const expectedStatus = field === "alg" ? "unverified" : "corrupt";
        assert.equal(
          recordRes.records[idx]!.status,
          expectedStatus,
          `verifyChainRecords status mismatch for ${field} at seq ${targetSeq}`,
        );
      }
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  });

  it("reordering, deleting, or duplicating entries in a signed chain always fails verification", async () => {
    const rng = createRng(BASE_SEED ^ 0x33333333);
    const { signer, spki } = makeEphemeralKeyProvider();
    const { entries, dir } = await buildSignedChain(rng, "fuzz-order", 10, signer);
    try {
      // Reorder: swap two distinct positions (both raw and with renumbered seq).
      for (let trial = 0; trial < 30; trial += 1) {
        const i = rng.int(0, entries.length - 1);
        let j = rng.int(0, entries.length - 2);
        if (j >= i) j += 1;

        const swapped = cloneEntries(entries);
        const tmp = swapped[i]!;
        swapped[i] = swapped[j]!;
        swapped[j] = tmp;

        const resRaw = await verifyChain(swapped, { publicKey: spki });
        assert.equal(resRaw.ok, false, `raw swap (${i}, ${j}) unexpectedly verified`);

        const renumbered = swapped.map((entry, idx) => ({ ...entry, seq: idx + 1 }));
        const resRenumbered = await verifyChain(renumbered, { publicKey: spki });
        assert.equal(
          resRenumbered.ok,
          false,
          `renumbered swap (${i}, ${j}) unexpectedly verified`,
        );
      }

      // Delete first or middle entry (note: tail truncation is a separate anchor property).
      for (let idx = 0; idx < entries.length - 1; idx += 1) {
        const deleted = cloneEntries(entries);
        deleted.splice(idx, 1);
        const resRaw = await verifyChain(deleted, { publicKey: spki });
        assert.equal(resRaw.ok, false, `deleting index ${idx} unexpectedly verified`);

        const renumbered = deleted.map((entry, k) => ({ ...entry, seq: k + 1 }));
        const resRenumbered = await verifyChain(renumbered, { publicKey: spki });
        assert.equal(
          resRenumbered.ok,
          false,
          `deleting index ${idx} with renumbered seq unexpectedly verified`,
        );
      }

      // Duplicate any entry in place.
      for (let idx = 0; idx < entries.length; idx += 1) {
        const dup = cloneEntries(entries);
        dup.splice(idx, 0, structuredClone(dup[idx]!));
        const res = await verifyChain(dup, { publicKey: spki });
        assert.equal(res.ok, false, `duplicating index ${idx} unexpectedly verified`);
      }
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  });

  it("cross-workspace splicing and chain concatenation always fail verification", async () => {
    const rng = createRng(BASE_SEED ^ 0x44444444);
    const { signer, spki } = makeEphemeralKeyProvider();
    const wsA = await buildSignedChain(rng, "workspace-alpha", 6, signer);
    const wsB = await buildSignedChain(rng, "workspace-beta", 6, signer);
    try {
      // Concatenate two valid chains signed by the same key.
      const concat = [...cloneEntries(wsA.entries), ...cloneEntries(wsB.entries)];
      assert.equal((await verifyChain(concat, { publicKey: spki })).ok, false);

      // Replace or insert random entry from workspace B into workspace A.
      for (let trial = 0; trial < 25; trial += 1) {
        const targetIdx = rng.int(0, wsA.entries.length - 1);
        const donorIdx = rng.int(0, wsB.entries.length - 1);
        const spliced = cloneEntries(wsA.entries);
        const donor = structuredClone(wsB.entries[donorIdx]!);
        spliced[targetIdx] = donor;
        assert.equal(
          (await verifyChain(spliced, { publicKey: spki })).ok,
          false,
          `cross-workspace splice (${donorIdx} -> ${targetIdx}) verified`,
        );

        // Even if the attacker rewrites envelope workspace and seq to match A.
        const disguised = cloneEntries(spliced);
        disguised[targetIdx] = {
          ...donor,
          workspace: "workspace-alpha",
          seq: targetIdx + 1,
        };
        assert.equal(
          (await verifyChain(disguised, { publicKey: spki })).ok,
          false,
          `disguised cross-workspace splice (${donorIdx} -> ${targetIdx}) verified`,
        );
      }
    } finally {
      await rm(wsA.dir, { recursive: true, force: true });
      await rm(wsB.dir, { recursive: true, force: true });
    }
  });

  it("malformed JSONL inputs, duplicate keys, bad UTF-8, and corrupt envelopes are rejected cleanly", async () => {
    const rng = createRng(BASE_SEED ^ 0x55555555);
    const { signer, spki } = makeEphemeralKeyProvider();
    const { path: validPath, dir, entries } = await buildSignedChain(rng, "fuzz-malformed", 3, signer);
    try {
      const validOk = await verifyLedgerFile(validPath, { publicKey: spki });
      assert.equal(validOk.ok, true);

      const sampleLine = JSON.stringify(entries[0]!);
      const malformedPayloads: Array<{ name: string; content: Buffer | string }> = [
        { name: "truncated-json", content: sampleLine.slice(0, Math.floor(sampleLine.length / 2)) + "\n" },
        { name: "non-object-array", content: "[1,2,3]\n" },
        { name: "non-object-primitive", content: "42\n" },
        { name: "non-object-null", content: "null\n" },
        { name: "duplicate-top-key", content: sampleLine.replace('"seq":1,', '"seq":1,"seq":1,') + "\n" },
        {
          name: "duplicate-body-key",
          content: sampleLine.replace('"workspace":"fuzz-malformed"', '"workspace":"fuzz-malformed","workspace":"evil"') + "\n",
        },
        {
          name: "lone-surrogate-escape",
          content: sampleLine.replace('"fuzz-malformed"', '"fuzz-\\uD800-malformed"') + "\n",
        },
        {
          name: "invalid-utf8-bytes",
          content: Buffer.concat([Buffer.from(sampleLine, "utf8"), Buffer.from([0xff, 0xfe, 0x0a])]),
        },
        {
          name: "missing-signature",
          content: JSON.stringify({ ...entries[0]!, signature: undefined }) + "\n",
        },
        {
          name: "wrong-seq-type",
          content: JSON.stringify({ ...entries[0]!, seq: "1" }) + "\n",
        },
        {
          name: "negative-seq",
          content: JSON.stringify({ ...entries[0]!, seq: -1 }) + "\n",
        },
        {
          name: "bad-hash-hex",
          content: JSON.stringify({ ...entries[0]!, hash: "z".repeat(64) }) + "\n",
        },
        {
          name: "trailing-garbage",
          content: sampleLine + "}garbage\n",
        },
      ];

      // Plus 30 seeded random byte-corrupted variants of a valid JSONL line.
      const validBytes = Buffer.from(sampleLine + "\n", "utf8");
      for (let i = 0; i < 30; i += 1) {
        const corrupted = Buffer.from(validBytes);
        const pos = rng.int(0, corrupted.length - 2);
        corrupted[pos] = (corrupted[pos]! + rng.int(1, 254)) & 0xff;
        malformedPayloads.push({ name: `byte-fuzz-${i}`, content: corrupted });
      }

      for (const item of malformedPayloads) {
        const filePath = join(dir, `${item.name}.jsonl`);
        await writeFile(filePath, item.content);
        let rejected = false;
        try {
          const parsed = await readLedgerEntries(filePath);
          const result = await verifyChain(parsed, { publicKey: spki });
          rejected = !result.ok;
        } catch {
          rejected = true;
        }
        assert.equal(rejected, true, `malformed payload '${item.name}' was accepted`);
      }
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  });
});
