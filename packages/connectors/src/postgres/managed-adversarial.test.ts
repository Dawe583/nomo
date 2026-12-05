import test from "node:test";
import assert from "node:assert/strict";
import { PGlite } from "@electric-sql/pglite";
import {
  managedPostgresAdapter,
  installManagedPostgres,
  type ManagedPostgresOptions,
} from "./managed.ts";
import type { Json, Prepared } from "../recovery.ts";

async function fixture(t: import("node:test").TestContext) {
  const db = new PGlite();
  t.after(() => db.close());
  await db.exec(
    "CREATE TABLE account(id integer PRIMARY KEY, balance integer NOT NULL); INSERT INTO account VALUES(1,10),(2,20)",
  );
  const options: ManagedPostgresOptions = {
    workspace: "test",
    schema: "nomo_recovery",
    tables: [
      { table: "public.account", primaryKey: ["id"], columns: ["balance"] },
    ],
    connect: async () => ({
      query: async <T>(sql: string, params?: readonly unknown[]) =>
        (await db.query<T>(sql, params ? [...params] : [])).rows,
      close: async () => {},
    }),
  };
  await installManagedPostgres(options);
  const adapter = managedPostgresAdapter(options);
  const args = (id: number, balance: number): Json => ({
    table: "public.account",
    action: "update",
    key: { id },
    values: { balance },
  });
  async function execute(id: string, row: number, balance: number) {
    const input = args(row, balance),
      observation = await adapter.preflight(input);
    const prepared = await adapter.prepare(input, observation, id);
    try {
      return { prepared, outcome: await adapter.execute(input, prepared, id) };
    } finally {
      await adapter.release(id);
    }
  }
  return { db, options, adapter, args, execute };
}

test("a recovery ID cannot claim success for a different operation capture", async (t) => {
  const f = await fixture(t),
    first = await f.execute("one", 1, 11),
    second = await f.execute("two", 2, 22);
  assert.equal(
    (await f.adapter.recover(first.prepared, first.outcome, "recovery")).status,
    "restored",
  );
  await assert.rejects(
    f.adapter.recover(second.prepared, second.outcome, "recovery"),
    /identity|digest|match|another/i,
  );
  assert.deepEqual(
    (
      await f.db.query<Record<string, unknown>>(
        "SELECT * FROM account ORDER BY id",
      )
    ).rows,
    [
      { id: 1, balance: 10 },
      { id: 2, balance: 22 },
    ],
  );
});

test("reconciliation rejects a capture belonging to another operation", async (t) => {
  const f = await fixture(t),
    first = await f.execute("one", 1, 11),
    second = await f.execute("two", 2, 22);
  await assert.rejects(
    f.adapter.reconcile("one", second.prepared),
    /identity|digest|match|capture/i,
  );
  assert.equal(
    (await f.adapter.reconcile("one", first.prepared)).status,
    "succeeded",
  );
});

test("recovery rejects a substituted before image instead of overwriting with invented data", async (t) => {
  const f = await fixture(t),
    operation = await f.execute("one", 1, 11);
  const substituted: Prepared = {
    ...operation.prepared,
    before: { id: 1, balance: 999 },
  };
  await assert.rejects(
    f.adapter.recover(substituted, operation.outcome, "recovery"),
    /identity|digest|match|capture/i,
  );
  assert.equal(
    (
      await f.db.query<Record<string, unknown>>(
        "SELECT balance FROM account WHERE id=1",
      )
    ).rows[0]?.balance,
    11,
  );
});

test("a replacement trigger function cannot conceal intervening human ABA writes", async (t) => {
  const f = await fixture(t),
    operation = await f.execute("one", 1, 11);
  const fn = (
    await f.db.query<{ name: string }>(
      "SELECT p.proname AS name FROM pg_trigger t JOIN pg_proc p ON p.oid=t.tgfoid WHERE t.tgrelid='account'::regclass AND NOT t.tgisinternal",
    )
  ).rows[0]!.name;
  assert.match(fn, /^revision_[a-f0-9]+$/);
  await f.db.exec(
    `CREATE OR REPLACE FUNCTION nomo_recovery.${fn}() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RETURN NULL; END $$; UPDATE account SET balance=30 WHERE id=1; UPDATE account SET balance=11 WHERE id=1`,
  );
  let rejected = false;
  try {
    rejected =
      (
        await f.adapter.recover(
          operation.prepared,
          operation.outcome,
          "recovery",
        )
      ).status === "conflict";
  } catch {
    rejected = true;
  }
  assert.equal(
    rejected,
    true,
    "a changed revision trigger must invalidate certification",
  );
  assert.equal(
    (
      await f.db.query<Record<string, unknown>>(
        "SELECT balance FROM account WHERE id=1",
      )
    ).rows[0]?.balance,
    11,
  );
});

test("failed receipt insertion rolls back the business mutation", async (t) => {
  const f = await fixture(t);
  await f.db.exec(
    "ALTER TABLE nomo_recovery.operations ADD CONSTRAINT reject_receipt CHECK(false)",
  );
  await assert.rejects(f.execute("one", 1, 11));
  assert.equal(
    (
      await f.db.query<Record<string, unknown>>(
        "SELECT balance FROM account WHERE id=1",
      )
    ).rows[0]?.balance,
    10,
  );
  assert.equal(
    (
      await f.db.query<Record<string, unknown>>(
        "SELECT count(*)::int AS n FROM nomo_recovery.operations",
      )
    ).rows[0]?.n,
    0,
  );
});

test("failed recovery receipt insertion rolls back the inverse", async (t) => {
  const f = await fixture(t),
    operation = await f.execute("one", 1, 11);
  await f.db.exec(
    "ALTER TABLE nomo_recovery.recoveries ADD CONSTRAINT reject_receipt CHECK(false)",
  );
  await assert.rejects(
    f.adapter.recover(operation.prepared, operation.outcome, "recovery"),
  );
  assert.equal(
    (
      await f.db.query<Record<string, unknown>>(
        "SELECT balance FROM account WHERE id=1",
      )
    ).rows[0]?.balance,
    11,
  );
  assert.equal(
    (
      await f.db.query<Record<string, unknown>>(
        "SELECT count(*)::int AS n FROM nomo_recovery.recoveries",
      )
    ).rows[0]?.n,
    0,
  );
});

test("inbound foreign keys, rules and generated columns fail closed as uncertified", async (t) => {
  const f = await fixture(t);
  await f.db.exec("CREATE TABLE child(id integer PRIMARY KEY, account_id integer REFERENCES account(id) ON DELETE CASCADE); INSERT INTO child VALUES(1,1)");
  await assert.rejects(f.execute("cascade-inbound", 1, 12), /cascade|referenced|cert/i);
  await f.db.exec("DROP TABLE child");
  await f.db.exec("CREATE RULE protect AS ON UPDATE TO account DO INSTEAD NOTHING");
  await assert.rejects(f.execute("rule", 1, 13), /rule|cert/i);
  await f.db.exec("DROP RULE protect ON account");
  await f.db.exec("ALTER TABLE account ADD COLUMN serial_no integer GENERATED ALWAYS AS IDENTITY");
  await assert.rejects(f.execute("generated", 1, 14), /generated|identity|cert/i);
  assert.equal((await f.db.query<{ balance: number }>("SELECT balance FROM account WHERE id=1")).rows[0]?.balance, 10);
  assert.equal(
    (
      await f.db.query<Record<string, unknown>>(
        "SELECT count(*)::int AS n FROM nomo_recovery.operations",
      )
    ).rows[0]?.n,
    0,
  );
});

test("recreating a table at the same name invalidates the old target capture", async (t) => {
  const f = await fixture(t),
    operation = await f.execute("one", 1, 11);
  await f.db.exec(
    "DROP TABLE account; CREATE TABLE account(id integer PRIMARY KEY, balance integer NOT NULL); INSERT INTO account VALUES(1,11),(2,200)",
  );
  await installManagedPostgres(f.options);
  let rejected = false;
  try {
    rejected =
      (
        await f.adapter.recover(
          operation.prepared,
          operation.outcome,
          "recovery",
        )
      ).status === "conflict";
  } catch {
    rejected = true;
  }
  assert.equal(
    rejected,
    true,
    "a replacement relation must not inherit an old relation recovery",
  );
  assert.deepEqual(
    (
      await f.db.query<Record<string, unknown>>(
        "SELECT * FROM account ORDER BY id",
      )
    ).rows,
    [
      { id: 1, balance: 11 },
      { id: 2, balance: 200 },
    ],
  );
});

for (const [name, mutation] of [
  [
    "a rewrite rule that swallows receipts",
    "CREATE RULE suppress_receipt AS ON INSERT TO nomo_recovery.operations DO INSTEAD NOTHING",
  ],
  [
    "a trigger on a receipt table",
    `CREATE FUNCTION nomo_recovery.reject_write() RETURNS trigger LANGUAGE plpgsql AS 'BEGIN RETURN NEW; END'; CREATE TRIGGER reject_write BEFORE INSERT ON nomo_recovery.operations FOR EACH ROW EXECUTE FUNCTION nomo_recovery.reject_write()`,
  ],
  [
    "an extra relation in the metadata schema",
    "CREATE TABLE nomo_recovery.unowned(id integer PRIMARY KEY)",
  ],
  [
    "an extra index on a receipt table",
    "CREATE INDEX operations_digest_idx ON nomo_recovery.operations(request_digest)",
  ],
  [
    "an extra constraint on a receipt table",
    "ALTER TABLE nomo_recovery.operations ADD CONSTRAINT digest_not_empty CHECK(request_digest <> '')",
  ],
  [
    "row level security on a receipt table",
    "ALTER TABLE nomo_recovery.operations ENABLE ROW LEVEL SECURITY",
  ],
  [
    "a poisoned receipt format default",
    "ALTER TABLE nomo_recovery.operations ALTER COLUMN format_version SET DEFAULT (2 + floor(random())::integer)",
  ],
  [
    "an unexpected receipt default",
    "ALTER TABLE nomo_recovery.operations ALTER COLUMN capture SET DEFAULT '{}'::jsonb",
  ],
] as const) {
  test(`execution refuses ${name}`, async (t) => {
    const f = await fixture(t);
    await f.db.exec(mutation);
    // Install refuses this layout, so it must not be executable either.
    await assert.rejects(
      installManagedPostgres(f.options),
      /malformed|structure/i,
    );
    // The refusal has to land before the mutation is prepared, let alone
    // executed: a committed change whose receipt the rule or trigger
    // discarded reported success and can never be recovered.
    await assert.rejects(
      f.adapter.preflight(f.args(1, 11)),
      /structure|migration|metadata/i,
    );
    assert.deepEqual(
      (
        await f.db.query<Record<string, unknown>>(
          "SELECT * FROM account ORDER BY id",
        )
      ).rows,
      [
        { id: 1, balance: 10 },
        { id: 2, balance: 20 },
      ],
    );
    for (const table of ["operations", "recoveries"]) {
      assert.deepEqual(
        (
          await f.db.query<{ count: number }>(
            `SELECT count(*)::int AS count FROM nomo_recovery.${table}`,
          )
        ).rows,
        [{ count: 0 }],
      );
    }
  });
}

// `prepare` re-certifies the metadata layout, but it locks the target rows,
// not the metadata tables, so a second session can commit DDL against
// `nomo_recovery.operations` in the window before `execute` writes the
// receipt. A rewrite rule with DO INSTEAD NOTHING and a BEFORE INSERT
// trigger with RETURN NULL both discard that row without raising an error.
//
// PGlite is a single in-process connection and cannot run two sessions, so
// the construct is created on the adapter's own still-open transaction
// rather than committed by a competing one. The statements planted below are
// the same ones a second session would commit, and what `execute` does with a
// receipt insert that returns no row does not depend on who created the rule.
// This is fixture evidence, not two-session certification.
for (const [name, planted] of [
  [
    "a rewrite rule that swallows the receipt",
    "CREATE RULE suppress_receipt AS ON INSERT TO nomo_recovery.operations DO INSTEAD NOTHING",
  ],
  [
    "a BEFORE INSERT trigger that swallows the receipt",
    `CREATE FUNCTION nomo_recovery.swallow_receipt() RETURNS trigger LANGUAGE plpgsql AS 'BEGIN RETURN NULL; END'; CREATE TRIGGER swallow_receipt BEFORE INSERT ON nomo_recovery.operations FOR EACH ROW EXECUTE FUNCTION nomo_recovery.swallow_receipt()`,
  ],
] as const) {
  test(`execution refuses to commit ${name} planted after prepare`, async (t) => {
    const f = await fixture(t);
    const input = f.args(1, 11);
    const prepared = await f.adapter.prepare(
      input,
      await f.adapter.preflight(input),
      "one",
    );
    await f.db.exec(planted);
    let refused = false;
    try {
      await f.adapter.execute(input, prepared, "one");
    } catch (error) {
      refused = true;
      assert.match(
        (error as Error).message,
        /receipt|RETURNING/i,
        "the refusal must name the receipt, not the mutation",
      );
    }
    assert.equal(
      refused,
      true,
      "a swallowed receipt must not report the operation as successful",
    );
    // `release` rolls the transaction back, so the reads below see committed
    // state rather than the aborted one the refused execute left behind.
    await f.adapter.release("one");
    assert.equal(
      (
        await f.db.query<Record<string, unknown>>(
          "SELECT balance FROM account WHERE id=1",
        )
      ).rows[0]?.balance,
      10,
      "a refused receipt must not leave the business mutation committed",
    );
    assert.equal(
      (
        await f.db.query<Record<string, unknown>>(
          "SELECT count(*)::int AS n FROM nomo_recovery.operations",
        )
      ).rows[0]?.n,
      0,
    );
  });
}

test("prepare refuses past the pending operations cap instead of pinning more connections", async (t) => {
  const db = new PGlite();
  t.after(() => db.close());
  await db.exec(
    "CREATE TABLE account(id integer PRIMARY KEY, balance integer NOT NULL); INSERT INTO account VALUES(1,10),(2,20)",
  );
  const options: ManagedPostgresOptions = {
    workspace: "test",
    schema: "nomo_recovery",
    maxPendingOperations: 1,
    tables: [
      { table: "public.account", primaryKey: ["id"], columns: ["balance"] },
    ],
    connect: async () => ({
      query: async <T>(sql: string, params?: readonly unknown[]) =>
        (await db.query<T>(sql, params ? [...params] : [])).rows,
      close: async () => {},
    }),
  };
  await installManagedPostgres(options);
  assert.throws(
    () => managedPostgresAdapter({ ...options, maxPendingOperations: 0 }),
    RangeError,
  );
  const adapter = managedPostgresAdapter(options);
  const input: Json = {
    table: "public.account",
    action: "update",
    key: { id: 1 },
    values: { balance: 11 },
  };
  const observation = await adapter.preflight(input);
  await adapter.prepare(input, observation, "first");
  try {
    await assert.rejects(
      adapter.prepare(input, observation, "second"),
      /Too many prepared operations/,
    );
  } finally {
    await adapter.release("first");
  }
});

test("cascade capture takes row locks in one global resource-sorted order", async (t) => {
  const db = new PGlite();
  t.after(() => db.close());
  await db.exec(
    "CREATE TABLE parent(id integer PRIMARY KEY, label text NOT NULL); CREATE TABLE child(id integer PRIMARY KEY, parent_id integer NOT NULL REFERENCES parent(id) ON DELETE CASCADE, label text NOT NULL); CREATE TABLE grandchild(id integer PRIMARY KEY, child_id integer NOT NULL REFERENCES child(id) ON DELETE CASCADE, label text NOT NULL); INSERT INTO parent VALUES(1,'remove'); INSERT INTO child VALUES(10,1,'remove-child'); INSERT INTO grandchild VALUES(100,10,'remove-grandchild')",
  );
  const lockOrder: string[] = [];
  const options: ManagedPostgresOptions = {
    workspace: "test",
    schema: "nomo_recovery",
    tables: [
      { table: "public.parent", primaryKey: ["id"], columns: ["label"] },
      { table: "public.child", primaryKey: ["id"], columns: ["parent_id", "label"] },
      { table: "public.grandchild", primaryKey: ["id"], columns: ["child_id", "label"] },
    ],
    connect: async () => ({
      query: async <T>(sql: string, params?: readonly unknown[]) => {
        if (
          sql.includes("pg_advisory_xact_lock") &&
          typeof params?.[0] === "string" &&
          params[0].startsWith("public.")
        )
          lockOrder.push(params[0]);
        return (await db.query<T>(sql, params ? [...params] : [])).rows;
      },
      close: async () => {},
    }),
  };
  await installManagedPostgres(options);
  const adapter = managedPostgresAdapter(options);
  const input: Json = {
    table: "public.parent",
    action: "delete",
    key: { id: 1 },
    values: {},
  };
  const observation = await adapter.preflight(input);
  assert.equal(lockOrder.length, 0);
  const prepared = await adapter.prepare(input, observation, "ordered");
  assert.equal(lockOrder.length, 3);
  // Breadth-first discovery walks parent, child, grandchild — an order shaped
  // by the data. The locks must land in the one order every concurrent capture
  // agrees on instead: sorted by resource, which here is child before
  // grandchild before parent, the reverse of discovery at both ends.
  assert.deepEqual(lockOrder, [...lockOrder].sort());
  assert.match(lockOrder[0]!, /^public\.child:/);
  assert.match(lockOrder[2]!, /^public\.parent:/);
  assert.ok(prepared);
  await adapter.release("ordered");
});

test("a tenant policy binding only a superstring setting does not certify the scope", async (t) => {
  const db = new PGlite();
  t.after(() => db.close());
  await db.exec(
    "CREATE TABLE account(id integer PRIMARY KEY, tenant_id text NOT NULL, balance integer NOT NULL); INSERT INTO account VALUES(1,'tenant-a',10); ALTER TABLE account ENABLE ROW LEVEL SECURITY; CREATE POLICY wrong_scope ON account USING (tenant_id=current_setting('void.tenant_idx',true)) WITH CHECK (tenant_id=current_setting('void.tenant_idx',true))",
  );
  const options: ManagedPostgresOptions = {
    workspace: "test",
    schema: "nomo_recovery",
    tenant: { column: "tenant_id", setting: "void.tenant_id" },
    tables: [
      { table: "public.account", primaryKey: ["id"], columns: ["balance"] },
    ],
    connect: async () => ({
      query: async <T>(sql: string, params?: readonly unknown[]) =>
        (await db.query<T>(sql, params ? [...params] : [])).rows,
      close: async () => {},
    }),
  };
  await installManagedPostgres(options);
  await db.query("SELECT set_config('void.tenant_id','tenant-a',false)");
  const adapter = managedPostgresAdapter(options);
  // The policy text contains the bare substring `void.tenant_id` only because
  // 'void.tenant_idx' contains it; nothing binds the configured setting, so
  // certification must refuse rather than admit an unscoped policy.
  await assert.rejects(
    adapter.preflight({
      table: "public.account",
      action: "update",
      key: { id: 1 },
      values: { balance: 11 },
    }),
    /RLS policy/,
  );
});
