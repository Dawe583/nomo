import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";

const schema = await readFile(new URL("./schema.sql", import.meta.url), "utf8");

test("public cloud tables deny Data API roles and enforce RLS", () => {
  for (const table of ["void_cloud_state", "void_cloud_ledger", "void_cloud_events"]) {
    assert.match(schema, new RegExp(`ALTER TABLE public\\.${table} ENABLE ROW LEVEL SECURITY`, "i"));
  }
  assert.match(schema, /REVOKE ALL ON TABLE public\.void_cloud_state, public\.void_cloud_ledger, public\.void_cloud_events FROM PUBLIC/i);
  assert.match(schema, /ARRAY\['anon', 'authenticated'\]/i);
});

test("immutable trigger function pins its search path", async () => {
  assert.match(schema, /RETURNS trigger LANGUAGE plpgsql SET search_path = '' AS/i);
  const migration = await readFile(
    new URL("./0002-immutable-function-search-path.sql", import.meta.url),
    "utf8",
  );
  assert.match(
    migration,
    /ALTER FUNCTION public\.void_cloud_immutable\(\) SET search_path = ''/i,
  );
  const accountMigration = await readFile(
    new URL("./0001-account-ownership.sql", import.meta.url),
    "utf8",
  );
  assert.match(
    accountMigration,
    /IF to_regprocedure\('public\.void_cloud_immutable\(\)'\) IS NOT NULL THEN\s+ALTER FUNCTION public\.void_cloud_immutable\(\) SET search_path = ''/i,
  );
});

test("append-only triggers cover truncate in fresh and migrated databases", async () => {
  // Broken by: row-only BEFORE UPDATE OR DELETE triggers, which TRUNCATE does
  // not fire, leaving the audit tables erasable by the connecting owner role.
  assert.match(
    schema,
    /BEFORE TRUNCATE ON public\.void_cloud_ledger FOR EACH STATEMENT EXECUTE FUNCTION public\.void_cloud_immutable\(\)/i,
  );
  assert.match(
    schema,
    /BEFORE TRUNCATE ON public\.void_cloud_events FOR EACH STATEMENT EXECUTE FUNCTION public\.void_cloud_immutable\(\)/i,
  );
  const migration = await readFile(
    new URL("./0003-append-only-truncate.sql", import.meta.url),
    "utf8",
  );
  assert.match(migration, /CREATE OR REPLACE FUNCTION public\.void_cloud_immutable\(\)/i);
  assert.match(migration, /BEFORE TRUNCATE ON public\.void_cloud_ledger FOR EACH STATEMENT/i);
  assert.match(migration, /BEFORE TRUNCATE ON public\.void_cloud_events FOR EACH STATEMENT/i);
});
