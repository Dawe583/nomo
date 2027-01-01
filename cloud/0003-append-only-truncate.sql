-- 0003 append-only truncate coverage
--
-- The row triggers added earlier refuse UPDATE and DELETE. They do not fire
-- for TRUNCATE, because TRUNCATE is statement-level DDL in PostgreSQL. This
-- migration closes that hole for databases already serving the cloud tables,
-- and cloud/schema.sql carries the same shape for a fresh database.
--
-- Every object is schema-qualified. The cloud application does not depend on
-- the caller's search_path to decide which table its audit rows live in.

BEGIN;

CREATE OR REPLACE FUNCTION public.void_cloud_immutable()
RETURNS trigger LANGUAGE plpgsql SET search_path = '' AS $$
BEGIN
  RAISE EXCEPTION 'NOMO ledger is append only';
END $$;

DO $$
BEGIN
  IF to_regclass('public.void_cloud_ledger') IS NOT NULL THEN
    EXECUTE 'DROP TRIGGER IF EXISTS void_cloud_ledger_truncate ON public.void_cloud_ledger';
    EXECUTE 'CREATE TRIGGER void_cloud_ledger_truncate BEFORE TRUNCATE ON public.void_cloud_ledger FOR EACH STATEMENT EXECUTE FUNCTION public.void_cloud_immutable()';
  END IF;
  IF to_regclass('public.void_cloud_events') IS NOT NULL THEN
    EXECUTE 'DROP TRIGGER IF EXISTS void_cloud_events_truncate ON public.void_cloud_events';
    EXECUTE 'CREATE TRIGGER void_cloud_events_truncate BEFORE TRUNCATE ON public.void_cloud_events FOR EACH STATEMENT EXECUTE FUNCTION public.void_cloud_immutable()';
  END IF;
END $$;

COMMIT;
