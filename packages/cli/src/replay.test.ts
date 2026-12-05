import test, { describe } from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, mkdir, rm, writeFile, readFile } from "node:fs/promises";
import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { fileURLToPath } from "node:url";
import { join } from "node:path";
import { tmpdir } from "node:os";

import {
  runReplayCommand,
  type ApplyReport,
  type InversePlan,
  type ReplayConnector,
  type SnapshotReference,
} from "./replay.ts";
import { readLedgerFeed, type FeedPage } from "../../ledger/src/feed.ts";
import { jsonlStore } from "../../ledger/src/store.ts";
import { entryHash } from "../../ledger/src/canonical.ts";
import { sha256Hex } from "../../ledger/src/sign.ts";
import { devKeyProvider } from "../../ledger/src/sign.ts";
import { LocalSnapshotStore } from "../../connectors/src/snapshot/local.ts";
import { parseStatement } from "../../connectors/src/postgres/parse.ts";
import type { QueryExecutor } from "../../connectors/src/postgres/capture.ts";
import type { ReplayExecutor } from "../../connectors/src/postgres/replay.ts";

const argsDigest = "sha256:" + "a".repeat(64);
const snapshotDigest = "sha256:" + "b".repeat(64) as `sha256:${string}`;

const page: FeedPage = {
  verified: true,
  signed: true,
  head: "c".repeat(64),
  records: [
    {
      seq: 7,
      at: "2026-09-01T00:00:00.000Z",
      tool: "postgres.row.update",
      klass: "r1",
      decision: "execute:completed",
      argsDigest,
      captureDigest: snapshotDigest,
      prevDigest: "0".repeat(64),
      keyId: "dev-fixture",
      digest: "c".repeat(64),
    },
  ],
};

const reference: SnapshotReference = {
  namespace: "workspace-a",
  digest: snapshotDigest,
  uri: "file:///snapshots/workspace-a/update.json",
};

const plan: InversePlan = {
  connector: "postgres",
  call: {
    tool: "postgres.row.update",
    connector: "postgres",
    arguments: {},
    workspace: "workspace-a",
  },
  capture: reference,
  steps: [
    {
      id: "restore-row",
      target: "public.accounts",
      operation: "update",
      dependsOn: [],
      inputDigest: snapshotDigest,
    },
  ],
  facts: [],
};

describe("runReplayCommand", () => {
  test("finds a manifest entry by args digest and prints the dry-run plan", async () => {
    const snapshotDir = await manifestDir([
      { digest: argsDigest, reference, tool: "postgres.row.update" },
    ]);
    const out: string[] = [];
    const err: string[] = [];
    let applied = false;
    const code = await runReplayCommand(
      ["--ledger", "ledger.jsonl", "--snapshot-dir", snapshotDir, "--seq", "7", "--dry-run"],
      { stdout: (line) => out.push(line), stderr: (line) => err.push(line) },
      {
        readFeed: async () => page,
        connectors: { postgres: fakeConnector({ apply: async () => { applied = true; return { applied: [], refused: [] }; } }) },
      },
    );

    assert.equal(code, 0);
    assert.equal(applied, false);
    assert.equal(err.length, 0);
    assert.match(out.join("\n"), /tool: postgres\.row\.update/);
    assert.match(out.join("\n"), /argsDigest: sha256:/);
    assert.match(out.join("\n"), /step restore-row: update public\.accounts/);
    assert.doesNotMatch(out.join("\n"), /arguments|password|payload/);
  });

  test("applies, then records the inversion on the chain it read from", async (t) => {
    const fixture = await persistedFixture();
    t.after(() => rm(fixture.root, { recursive: true, force: true }));
    let inverseReference: SnapshotReference | undefined;
    let appliedPlan: InversePlan | undefined;
    const out: string[] = [];
    const err: string[] = [];
    const code = await runReplayCommand(fixture.argv, {
      stdout: (line) => out.push(line),
      stderr: (line) => err.push(line),
      env: {},
    }, {
      signer: fixture.signer,
      connectors: {
        postgres: fakeConnector({
          inverse: async (capture) => {
            inverseReference = capture;
            return { ...plan, capture };
          },
          apply: async (received) => {
            appliedPlan = received;
            return { applied: ["restore-row"], refused: [] };
          },
        }),
      },
    });

    assert.equal(code, 0, err.join("\n"));
    assert.equal(inverseReference?.digest, appliedPlan?.capture.digest);
    assert.match(appliedPlan?.capture.uri ?? "", /snapshots\/postgres\//);
    assert.match(out.join("\n"), /applied: restore-row/);
    assert.match(out.join("\n"), new RegExp(`reversal: seq 2 records the inversion of seq 1 `));

    const page = await readLedgerFeed(fixture.ledgerPath, {
      publicKey: (id) => fixture.signer.publicKey(id),
    });
    assert.equal(page.records.length, 2);
    assert.deepEqual(page.records[1]?.reversal, { seq: 1, digest: page.records[0]?.digest });
    assert.equal(page.records[1]?.decision, "execute:reversal");
  });

  test("an apply that cannot sign the inversion refuses before dispatching", async (t) => {
    const fixture = await persistedFixture();
    t.after(() => rm(fixture.root, { recursive: true, force: true }));
    let applied = false;
    const err: string[] = [];
    const code = await runReplayCommand(fixture.argv, {
      stdout: () => {}, stderr: (line) => err.push(line), env: {},
    }, {
      signer: (await devKeyProvider({ dir: join(fixture.root, "other-keys"), env: {} })),
      connectors: { postgres: fakeConnector({ apply: async () => { applied = true; return { applied: ["restore-row"], refused: [] }; } }) },
    });

    assert.equal(code, 1);
    assert.equal(applied, false, "the inverse must not run when it cannot be recorded");
    assert.match(err.join("\n"), /not the key that wrote seq 1/);
  });

  test("a missing manifest match exits loudly", async () => {
    const snapshotDir = await manifestDir([
      { digest: "sha256:" + "d".repeat(64), reference, tool: "postgres.row.update" },
    ]);
    const err: string[] = [];
    const code = await runReplayCommand(
      ["--ledger", "ledger.jsonl", "--snapshot-dir", snapshotDir, "--seq", "7"],
      { stdout: () => {}, stderr: (line) => err.push(line) },
      { readFeed: async () => page, connectors: { postgres: fakeConnector() } },
    );

    assert.equal(code, 1);
    assert.match(err.join("\n"), /no snapshot manifest match/);
  });

  test("a missing connector exits loudly", async () => {
    const snapshotDir = await manifestDir([
      { digest: argsDigest, reference, tool: "postgres.row.update" },
    ]);
    const err: string[] = [];
    const code = await runReplayCommand(
      ["--ledger", "ledger.jsonl", "--snapshot-dir", snapshotDir, "--seq", "7"],
      { stdout: () => {}, stderr: (line) => err.push(line) },
      { readFeed: async () => page, connectors: {} },
    );

    assert.equal(code, 1);
    assert.match(err.join("\n"), /no connector for tool vendor postgres/);
  });

  test("drift refusal prints the report, exits one and records no inversion", async (t) => {
    const fixture = await persistedFixture();
    t.after(() => rm(fixture.root, { recursive: true, force: true }));
    const out: string[] = [];
    const report: ApplyReport = {
      applied: [],
      refused: [
        {
          stepId: "restore-row",
          reason: "drift",
          changed: [
            {
              target: "public.accounts",
              key: { id: "42" },
              field: "email",
              capturedDigest: snapshotDigest,
              currentDigest: "sha256:" + "e".repeat(64) as `sha256:${string}`,
            },
          ],
        },
      ],
    };

    const code = await runReplayCommand(
      fixture.argv,
      { stdout: (line) => out.push(line), stderr: () => {}, env: {} },
      { signer: fixture.signer, connectors: { postgres: fakeConnector({ apply: async () => report }) } },
    );

    assert.equal(code, 1);
    assert.match(out.join("\n"), /refused restore-row: drift/);
    assert.match(out.join("\n"), /public\.accounts/);
    assert.match(out.join("\n"), /email/);
    const after = await readLedgerFeed(fixture.ledgerPath, {
      publicKey: (id) => fixture.signer.publicKey(id),
    });
    assert.equal(after.records.length, 1, "a refused inverse claims nothing");
  });

  test("ledger chain verification failure refuses before manifest lookup", async () => {
    const dir = await mkdtemp(join(tmpdir(), "nomo-replay-ledger-"));
    const ledgerPath = join(dir, "default.jsonl");
    await writeFile(
      ledgerPath,
      JSON.stringify({
        workspace: "default",
        seq: 1,
        body: {
          at: "2026-09-01T00:00:00.000Z",
          tool: "postgres.row.update",
          klass: "r1",
          decision: "allow:resolved",
          argsDigest,
        },
        prev_hash: "0".repeat(64),
        hash: "f".repeat(64),
        key_id: "test",
        alg: "ed25519",
        signature: "ed25519:test",
      }) + "\n",
    );
    const snapshotDir = await manifestDir([
      { digest: argsDigest, reference, tool: "postgres.row.update" },
    ]);
    const err: string[] = [];

    const code = await runReplayCommand(
      ["--ledger", ledgerPath, "--snapshot-dir", snapshotDir, "--seq", "1"],
      { stdout: () => {}, stderr: (line) => err.push(line) },
      { connectors: { postgres: fakeConnector() } },
    );

    assert.equal(code, 1);
    assert.match(err.join("\n"), /ledger chain invalid/);
  });
});

async function manifestDir(records: readonly unknown[]): Promise<string> {
  const dir = await mkdtemp(join(tmpdir(), "nomo-replay-snapshots-"));
  await writeFile(join(dir, "manifest.jsonl"), records.map((record) => JSON.stringify(record)).join("\n") + "\n");
  return dir;
}

function fakeConnector(overrides: Partial<ReplayConnector> = {}): ReplayConnector {
  return {
    id: "postgres",
    surface: "postgres",
    inverse: async () => plan,
    apply: async () => ({ applied: ["restore-row"], refused: [] }),
    ...overrides,
  };
}


describe("persisted connector replay", () => {
  test("binary lists static connectors without needing a ledger or snapshot", async () => {
    const result = await binaryReplay(["--list-connectors"]);
    assert.equal(result.code, 0, result.stderr);
    assert.match(result.stdout, /postgres: executor absent.*NOMO_PG_URL/);
    assert.match(result.stdout, /s3: executor absent/);
  });

  test("connector listing does not confuse a URL with a working executor", async () => {
    const result = await binaryReplay(["--list-connectors"], { NOMO_PG_URL: "postgres://test:private-credential@127.0.0.1:1/example" });
    assert.equal(result.code, 0);
    assert.match(result.stdout, /postgres: connection configured.*validated on replay/);
    assert.doesNotMatch(result.stdout, /private-credential/);
  });

  test("connector listing reports an injected executor without calling it", async () => {
    const query: QueryExecutor["query"] = async () => { throw new Error("must not query"); };
    const out: string[] = [];
    const code = await runReplayCommand(["--list-connectors"], {
      stdout: (line) => out.push(line), stderr: () => {}, env: {},
    }, { exec: { query, begin: async()=>{}, commit: async()=>{}, rollback: async()=>{} } as ReplayExecutor });
    assert.equal(code, 0);
    assert.match(out.join("\n"), /postgres: executor configured/);
  });

  test("connector listing rejects extra replay flags", async () => {
    const result = await binaryReplay(["--list-connectors", "--seq", "1"]);
    assert.equal(result.code, 1);
    assert.match(result.stderr, /--list-connectors must be used alone/);
  });

  test("binary dry-run rebuilds postgres inverse steps from local snapshot bytes", async (t) => {
    const fixture = await persistedFixture();
    t.after(() => rm(fixture.root, { recursive: true, force: true }));
    const result = await binaryReplay([...fixture.argv, "--dry-run"]);
    assert.equal(result.code, 0, result.stderr);
    assert.match(result.stdout, /inverse plan: postgres/);
    assert.match(result.stdout, /step update-0-public.accounts: update public.accounts/);
    assert.doesNotMatch(result.stdout, /private-before-value|private-after-value/);
  });

  test("binary apply without postgres configuration fails closed", async (t) => {
    const fixture = await persistedFixture();
    t.after(() => rm(fixture.root, { recursive: true, force: true }));
    const result = await binaryReplay(fixture.argv);
    assert.equal(result.code, 1);
    assert.match(result.stderr, /ExecutorNotConfigured: postgres executor not configured/);
    assert.match(result.stderr, /NOMO_PG_URL/);
    assert.doesNotMatch(result.stdout, /applied:/);
  });

  test("a URL alone cannot pretend an executor adapter exists or echo credentials", async (t) => {
    const fixture = await persistedFixture();
    t.after(() => rm(fixture.root, { recursive: true, force: true }));
    const result = await binaryReplay(fixture.argv, { NOMO_PG_URL: "postgres://test:private-credential@127.0.0.1:1/example" });
    assert.equal(result.code, 1);
    assert.match(result.stderr, /Postgres connection failed/);
    assert.doesNotMatch(result.stderr, /private-credential/);
  });

  test("malformed snapshot JSON cannot leak its contents through parser errors", async (t) => {
    const fixture = await persistedFixture("postgres.row.update", new TextEncoder().encode('private-snapshot-content'));
    t.after(() => rm(fixture.root, { recursive: true, force: true }));
    const result = await binaryReplay([...fixture.argv, "--dry-run"]);
    assert.equal(result.code, 1);
    assert.match(result.stderr, /postgres inverse planning failed/);
    assert.doesNotMatch(result.stderr, /private-snapshot-content/);
  });

  test("snapshot corruption refuses before any executor query", async (t) => {
    const fixture = await persistedFixture();
    t.after(() => rm(fixture.root, { recursive: true, force: true }));
    await writeFile(fixture.snapshotPath, "{}");
    let queries = 0;
    const query: QueryExecutor["query"] = async <T>(): Promise<T[]> => { queries += 1; return []; };
    const err: string[] = [];
    const code = await runReplayCommand(fixture.argv, {
      stdout: () => {}, stderr: (line) => err.push(line), env: {},
    }, { exec: { query, begin: async()=>{}, commit: async()=>{}, rollback: async()=>{} } as ReplayExecutor });
    assert.equal(code, 1);
    assert.equal(queries, 0);
    assert.match(err.join("\n"), /snapshot digest mismatch/);
  });

  test("dry-run never calls even an injected executor", async (t) => {
    const fixture = await persistedFixture();
    t.after(() => rm(fixture.root, { recursive: true, force: true }));
    const query: QueryExecutor["query"] = async () => { throw new Error("must not query"); };
    const code = await runReplayCommand([...fixture.argv, "--dry-run"], {
      stdout: () => {}, stderr: () => {}, env: {},
    }, { exec: { query, begin: async()=>{}, commit: async()=>{}, rollback: async()=>{} } as ReplayExecutor });
    assert.equal(code, 0);
  });

  test("S3 apply without an adapter names the configuration failure", async (t) => {
    const fixture = await persistedFixture("s3.object.delete");
    t.after(() => rm(fixture.root, { recursive: true, force: true }));
    const result = await binaryReplay(fixture.argv);
    assert.equal(result.code, 1);
    assert.match(result.stderr, /ExecutorNotConfigured: s3 executor not configured/);
  });

  test("unknown vendors still fail rather than guessing a connector", async (t) => {
    const fixture = await persistedFixture("unknown.row.update");
    t.after(() => rm(fixture.root, { recursive: true, force: true }));
    const result = await binaryReplay([...fixture.argv, "--dry-run"]);
    assert.equal(result.code, 1);
    assert.match(result.stderr, /no connector for tool vendor unknown/);
  });

  test("the library executor seam applies a persisted inverse without a fake environment mode", async (t) => {
    const fixture = await persistedFixture();
    t.after(() => rm(fixture.root, { recursive: true, force: true }));
    const statements: string[] = [];
    const events: string[] = [];
    // The inverse apply verifies the restore by re-reading the rows inside the
    // transaction before it commits, so the mock has to model the mutation it
    // acknowledges: the row starts at the after value, the inverse update
    // rewrites it, and the post-restore read observes the before value.
    let row = { id: 42, status: "private-after-value" };
    const query: QueryExecutor["query"] = async <T>(sql: string, params?: readonly unknown[]): Promise<T[]> => {
      statements.push(sql);
      if (sql.startsWith("select")) return [{ ...row }] as T[];
      assert.deepEqual(params, ["private-before-value", "42"]);
      row = { ...row, status: "private-before-value" };
      return [];
    };
    const exec: ReplayExecutor = {
      query,
      begin: async () => { events.push("begin"); },
      commit: async () => { events.push("commit"); },
      rollback: async () => { events.push("rollback"); },
    };
    const out: string[] = [];
    const err: string[] = [];
    const code = await runReplayCommand(fixture.argv, {
      stdout: (line) => out.push(line), stderr: (line) => err.push(line), env: {},
    }, { exec, signer: fixture.signer });
    assert.equal(code, 0, err.join("\n"));
    assert.deepEqual(events, ["begin", "commit"]);
    assert.equal(statements.length, 3);
    assert.match(statements[0]!, /^select \* from "public"\."accounts"/);
    assert.match(statements[1]!, /^update "public"\."accounts"/);
    assert.match(statements[2]!, /^select \* from "public"\."accounts"/);
    assert.match(out.join("\n"), /applied: update-0-public.accounts/);
  });

  test("native executor errors never expose service payloads", async (t) => {
    const fixture = await persistedFixture();
    t.after(() => rm(fixture.root, { recursive: true, force: true }));
    for (const phase of ["query", "begin"] as const) {
      const fail = async (): Promise<never> => { throw new Error("private-driver-credential"); };
      const exec: ReplayExecutor = { query: fail, ...(phase === "begin" ? { begin: fail } : {}) };
      const out: string[] = [];
      const err: string[] = [];
      const code = await runReplayCommand(fixture.argv, {
        stdout: (line) => out.push(line), stderr: (line) => err.push(line), env: {},
      }, { exec, signer: fixture.signer });
      assert.equal(code, 1);
      assert.match(out.join("\n"), /refused transaction: internal_error/);
      assert.doesNotMatch([...out, ...err].join("\n"), /private-driver-credential/);
    }
  });

  test("persisted inverse refuses human drift and reports the changed field", async (t) => {
    const fixture = await persistedFixture();
    t.after(() => rm(fixture.root, { recursive: true, force: true }));
    const statements: string[] = [];
    const query: QueryExecutor["query"] = async <T>(sql: string): Promise<T[]> => {
      statements.push(sql);
      return [{ id: 42, status: "private-human-value" }] as T[];
    };
    const out: string[] = [];
    const code = await runReplayCommand(fixture.argv, {
      stdout: (line) => out.push(line), stderr: () => {}, env: {},
    }, { exec: { query, begin: async()=>{}, commit: async()=>{}, rollback: async()=>{} } as ReplayExecutor, signer: fixture.signer });
    assert.equal(code, 1);
    assert.equal(statements.length, 1);
    assert.match(out.join("\n"), /refused update-0-public.accounts: drift/);
    assert.match(out.join("\n"), /column status changed/);
    assert.doesNotMatch(out.join("\n"), /private-human-value|private-before-value/);
  });
});

async function persistedFixture(tool = "postgres.row.update", snapshotBytes?: Uint8Array) {
  const root = await mkdtemp(join(tmpdir(), "nomo-replay-persisted-"));
  const snapshotDir = join(root, "snapshots");
  const statement = parseStatement("update public.accounts set status = 'private-after-value' where id = 42");
  const image = {
    statement,
    rows: [{ table: "public.accounts", key: { id: "42" }, row: { id: 42, status: "private-before-value" }, dependencies: [] }],
    cascadeTables: [],
    capturedAt: "2026-09-01T00:00:00.000Z",
  };
  const captured = await LocalSnapshotStore(snapshotDir).put("postgres", snapshotBytes ?? new TextEncoder().encode(JSON.stringify(image)));
  await writeFile(join(snapshotDir, "manifest.jsonl"), JSON.stringify({ digest: argsDigest, reference: captured.reference, tool }) + "\n");
  const signer = await devKeyProvider({ dir: join(root, "keys"), env: {} });
  const ledgerDir = join(root, "ledger");
  await jsonlStore(signer, { dir: ledgerDir }).append({
    workspace: "test", at: image.capturedAt, tool, klass: "r1", decision: "execute:completed", captureDigest: captured.reference.digest, argsDigest,
  });
  return {
    root,
    signer,
    ledgerPath: join(ledgerDir, "test.jsonl"),
    snapshotPath: fileURLToPath(captured.reference.uri),
    argv: ["--ledger", join(ledgerDir, "test.jsonl"), "--snapshot-dir", snapshotDir, "--seq", "1", "--key", Buffer.from((await signer.publicKey(await signer.currentKeyId()))!).toString("base64")],
  };
}

async function binaryReplay(argv: readonly string[], env: NodeJS.ProcessEnv = {}) {
  const binary = fileURLToPath(new URL("../bin/nomo.mjs", import.meta.url));
  try {
    const result = await promisify(execFile)(process.execPath, [binary, "replay", ...argv], { env, timeout: 10000 });
    return { ...result, code: 0 };
  } catch (error) {
    const failure = error as Error & { code: number; stdout: string; stderr: string };
    return { code: failure.code, stdout: failure.stdout, stderr: failure.stderr };
  }
}


test("ambiguous before images refuse replay before calling a connector", async () => {
  let called = false;
  const errors: string[] = [];
  const entry = { digest: argsDigest, reference, tool: "postgres.row.update" };
  const code = await runReplayCommand(["--ledger", "unused", "--snapshot-dir", "unused", "--seq", "7"],
    { stdout: () => {}, stderr: line => errors.push(line) }, {
      readFeed: async () => page, readManifest: async () => [entry, entry],
      connectors: { postgres: fakeConnector({ apply: async () => { called = true; return { applied: [], refused: [] }; } }) },
    });
  assert.equal(code, 1); assert.equal(called, false); assert.match(errors.join("\n"), /ambiguous/);
});

test('apply refuses unsigned history, authorization-only records, and unbound manifests without invoking inverse',async()=>{
  for(const variant of [{...page,signed:false},{...page,records:page.records.map(r=>({...r,decision:'allow:resolved'}))},{...page,records:page.records.map(r=>({...r,captureDigest:'sha256:'+ 'd'.repeat(64)}))}]){
    let touched=false;const errors:string[]=[];
    const code=await runReplayCommand(['--ledger','unused','--snapshot-dir','unused','--seq','7'],{stdout:()=>{},stderr:line=>errors.push(line),env:{}},{readFeed:async()=>variant,readManifest:async()=>[{digest:argsDigest,reference,tool:'postgres.row.update'}],connectors:{postgres:{...fakeConnector({}),inverse:async()=>{touched=true;return plan}}}});
    assert.equal(code,1);assert.equal(touched,false);assert.match(errors.join('\n'),/authenticated|execution completion|captureDigest/);
  }
});

test('rewritten and rehashed signed ledger cannot authorize inverse execution',async t=>{
  const fixture=await persistedFixture();t.after(()=>rm(fixture.root,{recursive:true,force:true}));
  const path=fixture.argv[1]!,entry=JSON.parse((await readFile(path,'utf8')).trim());entry.body.tool='postgres.attacker';entry.hash=await entryHash(entry.body,entry.prev_hash,sha256Hex);await writeFile(path,JSON.stringify(entry)+'\n');
  let queries=0;const errors:string[]=[];const code=await runReplayCommand(fixture.argv,{stdout:()=>{},stderr:line=>errors.push(line),env:{}},{exec:{query:async()=>{queries++;return[]}}});
  assert.equal(code,1);assert.equal(queries,0);assert.match(errors.join('\n'),/signature/);
});

test('substituting another valid snapshot in manifest cannot redirect signed replay',async t=>{
  const fixture=await persistedFixture();t.after(()=>rm(fixture.root,{recursive:true,force:true}));
  const directory=join(fixture.root,'snapshots'),other=await LocalSnapshotStore(directory).put('postgres',new TextEncoder().encode('{}'));
  await writeFile(join(directory,'manifest.jsonl'),JSON.stringify({digest:argsDigest,tool:'postgres.row.update',reference:other.reference})+'\n');
  const errors:string[]=[];const code=await runReplayCommand(fixture.argv,{stdout:()=>{},stderr:line=>errors.push(line),env:{}},{exec:{query:async()=>{throw new Error('must not execute')}}});
  assert.equal(code,1);assert.match(errors.join('\n'),/captureDigest/);
});

test('replay rejects a malformed --key instead of silently decoding it', async () => {
  // Node's base64 decoder drops invalid characters without a word, so an
  // unvalidated decode turns a mistyped key into different bytes. The key
  // must be validated as a base64 SPKI public key before anything is read.
  const errors: string[] = [];
  let feedRead = false;
  const code = await runReplayCommand(
    ['--ledger', 'unused', '--snapshot-dir', 'unused', '--seq', '7', '--key', '!!!not-a-key!!!'],
    { stdout: () => {}, stderr: (line) => errors.push(line), env: {} },
    { readFeed: async () => { feedRead = true; return page; } },
  );
  assert.equal(code, 1);
  assert.equal(feedRead, false);
  assert.match(errors.join('\n'), /valid base64 SPKI/);
});

test('replay resolves the pinned trust file when neither --key nor NOMO_VERIFY_KEY is set', async t => {
  // `nomo init --pin-verify-key` is the documented provisioning flow. Before
  // the resolution was wired, replay consulted only --key and NOMO_VERIFY_KEY,
  // so an operator who pinned exactly as documented could never apply.
  const root = await mkdtemp(join(tmpdir(), 'nomo-replay-trust-'));
  t.after(() => rm(root, { recursive: true, force: true }));
  const signer = await devKeyProvider({ dir: join(root, 'keys'), env: {} });
  const spki = await signer.publicKey(await signer.currentKeyId());
  assert.ok(spki);
  const trustDir = join(root, '.nomo', 'trust');
  await mkdir(trustDir, { recursive: true, mode: 0o700 });
  await writeFile(join(trustDir, 'verify-ed25519.spki'), Buffer.from(spki).toString('base64') + '\n', { mode: 0o400 });
  const seen: unknown[] = [];
  let code = await runReplayCommand(
    ['--ledger', 'unused', '--snapshot-dir', 'unused', '--seq', '7', '--dry-run'],
    { stdout: () => {}, stderr: () => {}, env: { HOME: root } },
    {
      readFeed: async (_path, options) => { seen.push(options?.publicKey); return page; },
      readManifest: async () => [{ digest: argsDigest, reference, tool: 'postgres.row.update' }],
      connectors: { postgres: fakeConnector({}) },
    },
  );
  assert.equal(code, 0);
  assert.ok(seen[0] !== undefined, 'trust-file key was not resolved');
  // Without the trust file there is no key, and the read must say so.
  seen.length = 0;
  code = await runReplayCommand(
    ['--ledger', 'unused', '--snapshot-dir', 'unused', '--seq', '7', '--dry-run'],
    { stdout: () => {}, stderr: () => {}, env: { HOME: join(root, 'empty-home') } },
    {
      readFeed: async (_path, options) => { seen.push(options?.publicKey); return page; },
      readManifest: async () => [{ digest: argsDigest, reference, tool: 'postgres.row.update' }],
      connectors: { postgres: fakeConnector({}) },
    },
  );
  assert.equal(seen[0], undefined);
});
