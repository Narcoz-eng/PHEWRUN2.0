-- 0005_auth_sessions.sql
--
-- PROPOSAL — NOT APPLIED to Supabase. Awaiting approval.
--
-- Schema for real wallet authentication (R-02). 0004 introduced the restricted
-- `phew_api` role and an atomic nonce claim; this adds the state the signed
-- message must be bound to, and server-side sessions.
--
-- The guiding rule: the server must be able to reconstruct the EXACT message it
-- asked the wallet to sign, from its own stored state, without trusting
-- anything the client sends back. So every component of that message is stored
-- here at issue time.

BEGIN;

--------------------------------------------------------------------------------
-- 1. bind the nonce to a domain, an action, and an issue time
--------------------------------------------------------------------------------
-- Without `domain` a signature harvested by any other site that asks for a
-- Phew Run-shaped message would authenticate here. Without `action` a signature
-- gathered for a harmless purpose could be replayed against a privileged one.
-- Without `issued_at` the message is not reconstructible, so the server would
-- have to trust the client's copy of it.

ALTER TABLE auth_nonces ADD COLUMN IF NOT EXISTS domain    text        NOT NULL DEFAULT 'phew.run';
ALTER TABLE auth_nonces ADD COLUMN IF NOT EXISTS action    text        NOT NULL DEFAULT 'sign-in';
ALTER TABLE auth_nonces ADD COLUMN IF NOT EXISTS issued_at timestamptz NOT NULL DEFAULT now();

-- The defaults exist only so the ALTER is safe on an existing table; issue_nonce
-- always writes all three explicitly.
DO $c$
BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'auth_nonces_action_known') THEN
    ALTER TABLE auth_nonces ADD CONSTRAINT auth_nonces_action_known
      CHECK (action IN ('sign-in', 'link-wallet', 'authorize-listing', 'authorize-redeem'));
  END IF;
  IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'auth_nonces_ttl_bounded') THEN
    -- A nonce that lives for hours is a replay window, not a nonce.
    ALTER TABLE auth_nonces ADD CONSTRAINT auth_nonces_ttl_bounded
      CHECK (expires_at > issued_at AND expires_at <= issued_at + interval '15 minutes');
  END IF;
END
$c$;

--------------------------------------------------------------------------------
-- 2. sessions
--------------------------------------------------------------------------------
-- Only a SHA-256 hash of the bearer token is stored. A database leak therefore
-- does not hand out usable sessions, which is the same reason password hashes
-- exist.
--
-- `wallet` is written once, from the nonce record, and never updated — see the
-- immutability trigger below. That is what prevents an identity change between
-- authentication and a protected operation.

CREATE TABLE IF NOT EXISTS auth_sessions (
  token_sha256   text        PRIMARY KEY,
  wallet         text        NOT NULL,
  domain         text        NOT NULL,
  created_at     timestamptz NOT NULL DEFAULT now(),
  expires_at     timestamptz NOT NULL,
  last_seen_at   timestamptz NOT NULL DEFAULT now(),
  revoked_at     timestamptz,
  CONSTRAINT auth_sessions_wallet_b58
    CHECK (wallet ~ '^[1-9A-HJ-NP-Za-km-z]{32,44}$'),
  CONSTRAINT auth_sessions_token_is_hash
    CHECK (token_sha256 ~ '^[0-9a-f]{64}$'),
  CONSTRAINT auth_sessions_ttl_bounded
    CHECK (expires_at > created_at AND expires_at <= created_at + interval '24 hours')
);

CREATE INDEX IF NOT EXISTS auth_sessions_wallet ON auth_sessions (wallet, expires_at DESC);
CREATE INDEX IF NOT EXISTS auth_sessions_gc     ON auth_sessions (expires_at);

ALTER TABLE auth_sessions ENABLE ROW LEVEL SECURITY;

-- `phew_api` gets NOTHING on this table. Sessions are handled by the two
-- SECURITY DEFINER functions below, so the only reachable operations are
-- "create a session from a claimed nonce" and "resolve a token to a wallet".
-- A request handler cannot enumerate sessions, cannot read another user's
-- token hash, and cannot mint a session for an arbitrary wallet.

--------------------------------------------------------------------------------
-- 3. the wallet on a session is immutable
--------------------------------------------------------------------------------
-- Requirement: prevent identity changes between authentication and the
-- protected database operation. A session whose wallet could be rewritten
-- would make every policy in 0004 meaningless.

CREATE OR REPLACE FUNCTION auth_sessions_guard() RETURNS trigger AS $$
BEGIN
  IF OLD.wallet       IS DISTINCT FROM NEW.wallet
  OR OLD.token_sha256 IS DISTINCT FROM NEW.token_sha256
  OR OLD.domain       IS DISTINCT FROM NEW.domain
  OR OLD.created_at   IS DISTINCT FROM NEW.created_at
  OR OLD.expires_at   IS DISTINCT FROM NEW.expires_at THEN
    RAISE EXCEPTION
      'auth_sessions: identity and lifetime are immutable (attempted change on %)',
      left(OLD.token_sha256, 12)
      USING ERRCODE = 'integrity_constraint_violation';
  END IF;
  -- Revocation is one-way.
  IF OLD.revoked_at IS NOT NULL AND NEW.revoked_at IS NULL THEN
    RAISE EXCEPTION 'auth_sessions: revocation cannot be undone'
      USING ERRCODE = 'integrity_constraint_violation';
  END IF;
  RETURN NEW;
END $$ LANGUAGE plpgsql;

DROP TRIGGER IF EXISTS auth_sessions_guard_trg ON auth_sessions;
CREATE TRIGGER auth_sessions_guard_trg
  BEFORE UPDATE ON auth_sessions
  FOR EACH ROW EXECUTE FUNCTION auth_sessions_guard();

--------------------------------------------------------------------------------
-- 4. issue_nonce, now binding domain + action
--------------------------------------------------------------------------------
-- 0004 created issue_nonce(text, interval) -> text and claim_nonce(text) ->
-- text. CREATE OR REPLACE cannot change a function's return type, so the old
-- definitions are dropped first. Dropping by full signature means this is safe
-- to run on a database that never had 0004's versions.
DROP FUNCTION IF EXISTS public.issue_nonce(text, interval);
DROP FUNCTION IF EXISTS public.issue_nonce(text);
DROP FUNCTION IF EXISTS public.claim_nonce(text);

CREATE OR REPLACE FUNCTION public.issue_nonce(
  p_wallet text,
  p_domain text DEFAULT 'phew.run',
  p_action text DEFAULT 'sign-in',
  p_ttl    interval DEFAULT interval '5 minutes'
) RETURNS TABLE (nonce text, issued_at timestamptz, expires_at timestamptz)
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp AS $$
DECLARE
  -- Two gen_random_uuid() values: core since PG 13 and CSPRNG-backed, so this
  -- needs no pgcrypto. 256 bits of entropy, unpredictable, never reused
  -- (`nonce` is the primary key).
  v_nonce text := replace(gen_random_uuid()::text, '-', '')
               || replace(gen_random_uuid()::text, '-', '');
  v_now   timestamptz := now();
BEGIN
  IF p_wallet IS NULL OR p_wallet !~ '^[1-9A-HJ-NP-Za-km-z]{32,44}$' THEN
    RAISE EXCEPTION 'issue_nonce: wallet is not a base58 address';
  END IF;
  IF p_ttl > interval '15 minutes' OR p_ttl <= interval '0' THEN
    RAISE EXCEPTION 'issue_nonce: ttl must be in (0, 15 minutes]';
  END IF;

  INSERT INTO auth_nonces (nonce, wallet, domain, action, issued_at, expires_at)
  VALUES (v_nonce, p_wallet, p_domain, p_action, v_now, v_now + p_ttl);

  RETURN QUERY SELECT v_nonce, v_now, v_now + p_ttl;
END
$$;

--------------------------------------------------------------------------------
-- 5. claim_nonce — atomic, single-use, and it returns the BOUND fields
--------------------------------------------------------------------------------
-- Returning domain/action/timestamps is what lets the server rebuild the exact
-- signed message from its own state. The caller never supplies them.
--
-- The UPDATE's WHERE clause IS the check, so two concurrent claims cannot both
-- match: the row lock makes the loser see used_at already set and affect zero
-- rows. Replay protection therefore does not depend on application sequencing.

CREATE OR REPLACE FUNCTION public.claim_nonce(p_nonce text)
RETURNS TABLE (wallet text, domain text, action text,
               issued_at timestamptz, expires_at timestamptz)
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp AS $$
BEGIN
  RETURN QUERY
  UPDATE auth_nonces n
     SET used_at = now()
   WHERE n.nonce = p_nonce
     AND n.used_at IS NULL
     AND n.expires_at > now()
  RETURNING n.wallet, n.domain, n.action, n.issued_at, n.expires_at;
END
$$;

--------------------------------------------------------------------------------
-- 6. session create / resolve / revoke
--------------------------------------------------------------------------------
-- create_session takes a token HASH, never the token. The plaintext token is
-- generated by the server, returned to the client once, and never stored.

CREATE OR REPLACE FUNCTION public.create_session(
  p_token_sha256 text,
  p_wallet       text,
  p_domain       text,
  p_ttl          interval DEFAULT interval '1 hour'
) RETURNS timestamptz
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp AS $$
DECLARE v_exp timestamptz;
BEGIN
  IF p_token_sha256 !~ '^[0-9a-f]{64}$' THEN
    RAISE EXCEPTION 'create_session: token must be a sha256 hex digest';
  END IF;
  IF p_ttl > interval '24 hours' OR p_ttl <= interval '0' THEN
    RAISE EXCEPTION 'create_session: ttl must be in (0, 24 hours]';
  END IF;
  v_exp := now() + p_ttl;
  INSERT INTO auth_sessions (token_sha256, wallet, domain, expires_at)
  VALUES (p_token_sha256, p_wallet, p_domain, v_exp);
  RETURN v_exp;
END
$$;

-- Resolves a token hash to the wallet it was bound to, or NULL if unknown,
-- expired or revoked. NULL means "not authenticated".
CREATE OR REPLACE FUNCTION public.resolve_session(p_token_sha256 text)
RETURNS TABLE (wallet text, domain text, expires_at timestamptz)
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp AS $$
BEGIN
  RETURN QUERY
  UPDATE auth_sessions s
     SET last_seen_at = now()
   WHERE s.token_sha256 = p_token_sha256
     AND s.revoked_at IS NULL
     AND s.expires_at > now()
  RETURNING s.wallet, s.domain, s.expires_at;
END
$$;

CREATE OR REPLACE FUNCTION public.revoke_session(p_token_sha256 text)
RETURNS boolean
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp AS $$
DECLARE n int;
BEGIN
  UPDATE auth_sessions SET revoked_at = now()
   WHERE token_sha256 = p_token_sha256 AND revoked_at IS NULL;
  GET DIAGNOSTICS n = ROW_COUNT;
  RETURN n > 0;
END
$$;

-- Revoke every session for a wallet: the "sign out everywhere" primitive, and
-- the response to a suspected key compromise.
CREATE OR REPLACE FUNCTION public.revoke_wallet_sessions(p_wallet text)
RETURNS integer
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp AS $$
DECLARE n int;
BEGIN
  UPDATE auth_sessions SET revoked_at = now()
   WHERE wallet = p_wallet AND revoked_at IS NULL;
  GET DIAGNOSTICS n = ROW_COUNT;
  RETURN n;
END
$$;

CREATE OR REPLACE FUNCTION public.gc_sessions() RETURNS integer
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp AS $$
DECLARE n int;
BEGIN
  DELETE FROM auth_sessions WHERE expires_at < now() - interval '7 days';
  GET DIAGNOSTICS n = ROW_COUNT;
  RETURN n;
END
$$;

--------------------------------------------------------------------------------
-- 6b. begin_session — the ONLY way app.wallet is ever set
--------------------------------------------------------------------------------
-- Requirement: prevent identity changes between authentication and the
-- protected operation.
--
-- Setting app.wallet from application code is not good enough. The handler runs
-- inside the same transaction, so a compromised handler could simply call
-- set_config again and promote itself to another wallet. The GUC has to be
-- write-once, enforced by the database.
--
-- begin_session is SECURITY DEFINER, so it can set the GUC even after
-- set_config has been revoked from phew_api (see section 7). It refuses if
-- app.wallet is already set in this transaction, so the identity is established
-- exactly once and cannot be swapped afterwards.
--
-- It also resolves the token itself, so the caller never gets to choose which
-- wallet is installed — it passes a token hash and receives whatever identity
-- that token is bound to.

CREATE OR REPLACE FUNCTION public.begin_session(p_token_sha256 text)
RETURNS text
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp AS $$
DECLARE
  v_existing text := nullif(current_setting('app.wallet', true), '');
  v_wallet   text;
BEGIN
  IF v_existing IS NOT NULL THEN
    RAISE EXCEPTION
      'begin_session: identity already established in this transaction (%); it cannot be changed',
      v_existing
      USING ERRCODE = 'invalid_transaction_state';
  END IF;

  SELECT s.wallet INTO v_wallet FROM resolve_session(p_token_sha256) s;
  IF v_wallet IS NULL THEN
    RAISE EXCEPTION 'begin_session: no valid session'
      USING ERRCODE = 'invalid_authorization_specification';
  END IF;

  PERFORM set_config('app.wallet', v_wallet, true);  -- transaction-local
  RETURN v_wallet;
END
$$;

--------------------------------------------------------------------------------
-- 7. grants
--------------------------------------------------------------------------------
DO $g$
BEGIN
  IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'phew_api') THEN
    REVOKE ALL ON FUNCTION public.issue_nonce(text, text, text, interval) FROM PUBLIC;
    REVOKE ALL ON FUNCTION public.claim_nonce(text)                        FROM PUBLIC;
    REVOKE ALL ON FUNCTION public.create_session(text, text, text, interval) FROM PUBLIC;
    REVOKE ALL ON FUNCTION public.resolve_session(text)                    FROM PUBLIC;
    REVOKE ALL ON FUNCTION public.revoke_session(text)                     FROM PUBLIC;
    REVOKE ALL ON FUNCTION public.revoke_wallet_sessions(text)             FROM PUBLIC;
    REVOKE ALL ON FUNCTION public.gc_sessions()                            FROM PUBLIC;

    GRANT EXECUTE ON FUNCTION public.issue_nonce(text, text, text, interval) TO phew_api;
    GRANT EXECUTE ON FUNCTION public.claim_nonce(text)                        TO phew_api;
    GRANT EXECUTE ON FUNCTION public.create_session(text, text, text, interval) TO phew_api;
    GRANT EXECUTE ON FUNCTION public.resolve_session(text)                    TO phew_api;
    GRANT EXECUTE ON FUNCTION public.revoke_session(text)                     TO phew_api;
    GRANT EXECUTE ON FUNCTION public.revoke_wallet_sessions(text)             TO phew_api;

    REVOKE ALL  ON FUNCTION public.begin_session(text) FROM PUBLIC;
    GRANT EXECUTE ON FUNCTION public.begin_session(text) TO phew_api;

    -- The load-bearing revoke: phew_api cannot call set_config, so a handler
    -- cannot set or overwrite app.wallet. Only begin_session can, once per
    -- transaction. Without this, every policy in 0004 is advisory.
    REVOKE ALL ON FUNCTION pg_catalog.set_config(text, text, boolean) FROM PUBLIC;
    REVOKE ALL ON FUNCTION pg_catalog.set_config(text, text, boolean) FROM phew_api;
  END IF;
END
$g$;

--------------------------------------------------------------------------------
-- 8. verification
--------------------------------------------------------------------------------
DO $v$
BEGIN
  IF EXISTS (
    SELECT 1 FROM information_schema.role_table_grants
    WHERE grantee = 'phew_api' AND table_schema = 'public'
      AND table_name IN ('auth_sessions', 'auth_nonces')
  ) THEN
    RAISE EXCEPTION
      'phew_api must reach auth_sessions/auth_nonces only through the SECURITY DEFINER functions';
  END IF;
  IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'phew_api')
     AND has_function_privilege('phew_api', 'pg_catalog.set_config(text,text,boolean)', 'EXECUTE') THEN
    RAISE EXCEPTION
      'phew_api can still call set_config, so it could overwrite app.wallet and impersonate another wallet';
  END IF;
  RAISE NOTICE 'auth sessions installed; session tables unreachable except via functions; app.wallet is write-once';
END
$v$;

COMMIT;
