-- 0003_rls_denyall.sql
--
-- Enable RLS on every table in `public`, with NO policies. This is a
-- deliberate deny-all, not an oversight.
--
-- WHY DENY-ALL IS CORRECT HERE
-- Supabase exposes `public` through PostgREST to the `anon` and
-- `authenticated` roles. Our architecture (docs/architecture/05-api-specification.md)
-- has the frontend talk to our own Fastify API, never to PostgREST. The
-- backend connects as `service_role`, which bypasses RLS entirely, so this
-- closes the public surface without affecting the application at all.
--
-- WHAT WAS EXPOSED BEFORE THIS
--   auth_nonces   SIWS single-use nonces. Readable or deletable by anyone
--                 with the anon key — a direct path to signature replay.
--   audit_log     the privileged-action trail, writable by anyone.
--   fee_ledger    protocol fee records.
--   wallets       including rows with is_public = false. That column exists
--                 precisely because a wallet address is a complete financial
--                 history; PostgREST served them regardless.
--   positions / nfts / grid_items / trades — full indexed state.
--
-- IF A TABLE EVER NEEDS PUBLIC READ
-- Do NOT disable RLS. Add a policy scoped to exactly the rows and columns
-- intended, e.g.:
--   CREATE POLICY collections_public_read ON collections
--     FOR SELECT TO anon USING (active);
-- and add it as a new migration so the grant is reviewable in git history.

-- Atomic. Without this the migration applies statement-at-a-time: a failure
-- partway through leaves a partially-built schema behind. Verified on
-- PostgreSQL 17.6 by injecting a failure at the end of this file --
-- without the transaction, chain_events, positions_guard_trg and all four
-- monthly partitions survived the failure; with it, nothing did.
--
-- Atomicity belongs to the migration, not to whoever remembers to pass
-- psql --single-transaction.
BEGIN;

DO $rls$
DECLARE t record;
BEGIN
  FOR t IN
    SELECT c.relname
    FROM pg_class c
    JOIN pg_namespace n ON n.oid = c.relnamespace
    WHERE n.nspname = 'public'
      AND c.relkind IN ('r', 'p')          -- ordinary + partitioned tables
      AND NOT c.relrowsecurity
  LOOP
    EXECUTE format('ALTER TABLE public.%I ENABLE ROW LEVEL SECURITY', t.relname);
    RAISE NOTICE 'RLS enabled on public.%', t.relname;
  END LOOP;
END
$rls$;

-- Fail the migration if anything in `public` is still unprotected. Re-running
-- this file is a no-op, so it doubles as a drift check in CI.
DO $verify$
DECLARE n int;
BEGIN
  SELECT count(*) INTO n
  FROM pg_class c JOIN pg_namespace n2 ON n2.oid = c.relnamespace
  WHERE n2.nspname = 'public' AND c.relkind IN ('r','p') AND NOT c.relrowsecurity;
  IF n > 0 THEN
    RAISE EXCEPTION '% table(s) in public still have RLS disabled', n;
  END IF;
END
$verify$;
COMMIT;
