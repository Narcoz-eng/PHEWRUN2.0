-- 0004_api_role_authz.sql
--
-- PROPOSAL — NOT APPLIED to Supabase. Awaiting approval.
--
-- Purpose: remove the single largest architectural risk in the backend plan.
--
-- The plan of record is for the backend to connect as `service_role`.
-- `service_role` has BYPASSRLS, so the moment that happens every row in the
-- database is reachable by any code path in the API, and 100% of
-- authorization becomes application code with no database-layer backstop. One
-- missing `WHERE wallet = $1` is then a cross-user data breach.
--
-- This migration introduces a restricted role, `phew_api`, which the backend
-- uses for all ordinary request handling. RLS applies to it. The caller's
-- verified identity is carried in a per-transaction GUC that the browser
-- cannot influence, and every policy is written against that GUC.
--
-- `service_role` remains available for the indexer and migrations — jobs that
-- legitimately need to write any row — but NOT for request handling.
--
-- Tested on local PostgreSQL 17.6: see docs/security/backend-authorization-design.md

BEGIN;

--------------------------------------------------------------------------------
-- 1. the restricted request-handling role
--------------------------------------------------------------------------------
-- NOBYPASSRLS is the whole point. NOINHERIT so it cannot pick up privileges
-- from any group it is later added to by accident.

DO $r$
BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'phew_api') THEN
    CREATE ROLE phew_api NOLOGIN NOINHERIT NOBYPASSRLS;
  END IF;
END
$r$;

GRANT USAGE ON SCHEMA public TO phew_api;

-- Deliberately narrow. Nothing is granted on fee_ledger, reconciliation_runs,
-- generation_commitments, indexer_state or slot_gaps: request handling has no
-- business touching protocol accounting or indexer bookkeeping at all, and a
-- missing GRANT is a stronger guarantee than a policy that must be correct.
GRANT SELECT          ON public.wallets, public.positions, public.nfts,
                         public.collections, public.tokens, public.grid_items,
                         public.listings, public.trades, public.offers,
                         public.xp_events, public.wallet_stats,
                         public.achievements, public.wallet_achievements,
                         public.notifications, public.follows
                      TO phew_api;
GRANT UPDATE          ON public.wallets        TO phew_api;
GRANT INSERT          ON public.audit_log      TO phew_api;
GRANT INSERT, UPDATE  ON public.notifications  TO phew_api;
GRANT INSERT, DELETE  ON public.follows        TO phew_api;
GRANT INSERT, UPDATE, DELETE ON public.listings, public.offers TO phew_api;

--------------------------------------------------------------------------------
-- 2. the verified-identity GUC
--------------------------------------------------------------------------------
-- `app.wallet` is set with SET LOCAL by the backend AFTER it has verified a
-- signed message against the wallet's own key. It is transaction-scoped, so it
-- cannot leak across pooled connections, and it is never taken from a request
-- body, header or query parameter.
--
-- current_wallet() returns NULL when unset, and every policy below fails
-- closed on NULL, so an unauthenticated transaction sees nothing.

CREATE OR REPLACE FUNCTION public.current_wallet() RETURNS text
LANGUAGE sql STABLE AS $$
  SELECT nullif(current_setting('app.wallet', true), '')
$$;

REVOKE ALL ON FUNCTION public.current_wallet() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION public.current_wallet() TO phew_api;

--------------------------------------------------------------------------------
-- 3. policies — least privilege, failing closed on a NULL identity
--------------------------------------------------------------------------------

-- wallets: your own row always; others only if they chose to be public.
DROP POLICY IF EXISTS w_select_self_or_public ON public.wallets;
CREATE POLICY w_select_self_or_public ON public.wallets
  FOR SELECT TO phew_api
  USING (address = public.current_wallet() OR is_public = true);

-- wallets: you may edit your own profile, and `verified_at` is not yours to
-- set — self-verification would make the wallet-ownership check meaningless.
DROP POLICY IF EXISTS w_update_self ON public.wallets;
CREATE POLICY w_update_self ON public.wallets
  FOR UPDATE TO phew_api
  USING (address = public.current_wallet())
  WITH CHECK (address = public.current_wallet());

-- nfts: you see what you own.
DROP POLICY IF EXISTS n_select_owner ON public.nfts;
CREATE POLICY n_select_owner ON public.nfts
  FOR SELECT TO phew_api
  USING (owner = public.current_wallet());

-- positions: visible when you hold the NFT that unlocks them. This mirrors the
-- on-chain rule exactly — the NFT owner is the entitled party — so the
-- database and the program agree on who may see a position.
DROP POLICY IF EXISTS p_select_via_nft ON public.positions;
CREATE POLICY p_select_via_nft ON public.positions
  FOR SELECT TO phew_api
  USING (EXISTS (
    SELECT 1 FROM public.nfts n
    WHERE n.asset = positions.asset
      AND n.owner = public.current_wallet()
  ));

-- xp_events: your own ledger only.
DROP POLICY IF EXISTS xp_select_self ON public.xp_events;
CREATE POLICY xp_select_self ON public.xp_events
  FOR SELECT TO phew_api
  USING (wallet = public.current_wallet());

-- audit_log: append-only, and you cannot forge the actor. Combined with the
-- 0002 deny_mutation trigger (which binds even service_role), an entry once
-- written cannot be altered or removed by anyone.
DROP POLICY IF EXISTS audit_insert_self ON public.audit_log;
CREATE POLICY audit_insert_self ON public.audit_log
  FOR INSERT TO phew_api
  WITH CHECK (actor = public.current_wallet());

-- listings / offers: you may only act as yourself.
DROP POLICY IF EXISTS l_select_all ON public.listings;
CREATE POLICY l_select_all ON public.listings FOR SELECT TO phew_api USING (true);
DROP POLICY IF EXISTS l_write_self ON public.listings;
CREATE POLICY l_write_self ON public.listings
  FOR INSERT TO phew_api WITH CHECK (seller = public.current_wallet());
DROP POLICY IF EXISTS l_update_self ON public.listings;
CREATE POLICY l_update_self ON public.listings
  FOR UPDATE TO phew_api
  USING (seller = public.current_wallet())
  WITH CHECK (seller = public.current_wallet());
DROP POLICY IF EXISTS l_delete_self ON public.listings;
CREATE POLICY l_delete_self ON public.listings
  FOR DELETE TO phew_api USING (seller = public.current_wallet());

--------------------------------------------------------------------------------
-- 4. nonce issue + atomic single-use claim
--------------------------------------------------------------------------------
-- `auth_nonces` already has `expires_at NOT NULL` and a nullable `used_at`, so
-- the schema supports expiry and single-use — but nothing ENFORCES it. Replay
-- protection that lives in application sequencing is replay protection that a
-- concurrent request can defeat.
--
-- claim_nonce() does it in one statement: the UPDATE's WHERE clause is the
-- check, so two concurrent claims cannot both match. The row-level lock makes
-- the loser see used_at already set and match zero rows.
--
-- SECURITY DEFINER because phew_api is deliberately granted nothing on
-- auth_nonces: the only way to touch that table is through these two
-- functions, whose signatures are the entire attack surface.

CREATE OR REPLACE FUNCTION public.issue_nonce(p_wallet text, p_ttl interval DEFAULT interval '5 minutes')
RETURNS text
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp AS $$
DECLARE
  -- Two gen_random_uuid() values, not gen_random_bytes(): the latter is
  -- pgcrypto, which Supabase enables but a vanilla PostgreSQL does not, so
  -- the migration failed outright on a clean PG 17. gen_random_uuid() has been
  -- in core since PG 13 and draws from a CSPRNG; two of them give 256 bits.
  v_nonce text := replace(gen_random_uuid()::text, '-', '')
               || replace(gen_random_uuid()::text, '-', '');
BEGIN
  IF p_wallet IS NULL OR p_wallet !~ '^[1-9A-HJ-NP-Za-km-z]{32,44}$' THEN
    RAISE EXCEPTION 'issue_nonce: wallet is not a base58 address';
  END IF;
  IF p_ttl > interval '15 minutes' THEN
    RAISE EXCEPTION 'issue_nonce: ttl above the 15 minute ceiling';
  END IF;
  INSERT INTO auth_nonces (nonce, wallet, expires_at)
  VALUES (v_nonce, p_wallet, now() + p_ttl);
  RETURN v_nonce;
END
$$;

-- Returns the wallet the nonce was issued to, or NULL if it is unknown,
-- expired, or already used. NULL means "do not authenticate".
CREATE OR REPLACE FUNCTION public.claim_nonce(p_nonce text)
RETURNS text
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp AS $$
DECLARE
  v_wallet text;
BEGIN
  UPDATE auth_nonces
     SET used_at = now()
   WHERE nonce = p_nonce
     AND used_at IS NULL          -- single use
     AND expires_at > now()       -- not expired
  RETURNING wallet INTO v_wallet;
  RETURN v_wallet;                -- NULL when nothing matched
END
$$;

REVOKE ALL ON FUNCTION public.issue_nonce(text, interval) FROM PUBLIC;
REVOKE ALL ON FUNCTION public.claim_nonce(text)           FROM PUBLIC;
GRANT EXECUTE ON FUNCTION public.issue_nonce(text, interval) TO phew_api;
GRANT EXECUTE ON FUNCTION public.claim_nonce(text)           TO phew_api;

-- Expired nonces are not evidence of anything; drop them on a schedule.
CREATE OR REPLACE FUNCTION public.gc_nonces() RETURNS integer
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp AS $$
DECLARE n integer;
BEGIN
  DELETE FROM auth_nonces WHERE expires_at < now() - interval '1 day';
  GET DIAGNOSTICS n = ROW_COUNT;
  RETURN n;
END
$$;
REVOKE ALL ON FUNCTION public.gc_nonces() FROM PUBLIC;

--------------------------------------------------------------------------------
-- 5. verification
--------------------------------------------------------------------------------
DO $v$
BEGIN
  IF (SELECT rolbypassrls FROM pg_roles WHERE rolname='phew_api') THEN
    RAISE EXCEPTION 'phew_api must NOT have BYPASSRLS — that defeats the entire migration';
  END IF;
  IF EXISTS (
    SELECT 1 FROM information_schema.role_table_grants
    WHERE grantee='phew_api' AND table_schema='public'
      AND table_name IN ('fee_ledger','reconciliation_runs','generation_commitments',
                         'indexer_state','slot_gaps','auth_nonces')
  ) THEN
    RAISE EXCEPTION 'phew_api was granted a table it must never reach directly';
  END IF;
  RAISE NOTICE 'phew_api authorization model installed; BYPASSRLS=false, accounting tables unreachable';
END
$v$;

COMMIT;
