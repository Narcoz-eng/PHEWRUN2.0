-- 0006_runtime_role_isolation.sql
--
-- PROPOSAL — NOT APPLIED to Supabase. Awaiting approval.
--
-- Closes the deployment gap that kept R-02 from being resolved.
--
-- 0004 created `phew_api` (NOBYPASSRLS) and the tests reached it with
-- `SET LOCAL ROLE phew_api` from an owner connection. That is adequate for a
-- test and inadequate for production: a compromised handler on an owner
-- connection can issue `RESET ROLE` and get the owner back. Every policy in
-- 0004 and every guarantee in 0005 then evaporates, because the attacker is
-- the table owner and table owners bypass RLS on their own tables.
--
-- The fix is that the runtime connection must LOG IN as a role that has
-- nothing to escape to.
--
--   phew_api         existing, NOLOGIN. The privilege set. Owns nothing.
--   phew_api_login   NEW, LOGIN. Member of phew_api and of nothing else.
--                    Not an owner. No BYPASSRLS. No SUPERUSER. No CREATEROLE.
--   phew_migrator    NEW, NOLOGIN marker role documenting that migration
--                    credentials are separate from runtime credentials.
--
-- `RESET ROLE` returns the session to its LOGIN role, which for
-- phew_api_login is phew_api_login — a role with no privileges of its own
-- beyond its phew_api membership. There is no owner context to return to.

BEGIN;

--------------------------------------------------------------------------------
-- 1. the runtime login role
--------------------------------------------------------------------------------
-- The password is NOT set here. A migration file lives in git; a credential
-- must not. Set it out of band:
--     ALTER ROLE phew_api_login WITH PASSWORD '<from the secret manager>';
-- On Supabase, or anywhere using IAM/connection pooling, prefer that
-- mechanism over a password entirely.

DO $r$
BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'phew_api_login') THEN
    CREATE ROLE phew_api_login LOGIN
      NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT NOREPLICATION NOBYPASSRLS;
  END IF;

  -- Marker role: migrations run as the owner, runtime does not. Having the
  -- role exist makes the separation visible in \du rather than only in prose.
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'phew_migrator') THEN
    CREATE ROLE phew_migrator NOLOGIN
      NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT NOREPLICATION NOBYPASSRLS;
  END IF;
END
$r$;

-- NOINHERIT on phew_api_login is deliberate: privileges arrive only via an
-- explicit `SET ROLE phew_api`, which is what the connection does once at
-- startup. Nothing is picked up implicitly.
GRANT phew_api TO phew_api_login;

-- Explicitly NOT granted: any ownership, CREATE on any schema, and membership
-- in any other role. Asserted in section 4.
REVOKE ALL ON SCHEMA public FROM phew_api_login;
GRANT USAGE ON SCHEMA public TO phew_api_login;

--------------------------------------------------------------------------------
-- 2. deny the escape routes
--------------------------------------------------------------------------------
-- `SET ROLE` can only reach roles the session role is a member of, so the
-- membership list IS the containment. phew_api_login is a member of exactly
-- one role, which itself has no memberships.
--
-- Section 4 asserts that, because a future `GRANT pg_read_all_data TO
-- phew_api_login` — or membership in the owner — would silently undo this
-- entire migration.

--------------------------------------------------------------------------------
-- 3. SECURITY DEFINER audit
--------------------------------------------------------------------------------
-- Every SECURITY DEFINER function is a potential privilege-escalation path: it
-- runs as its owner. Three properties must hold for each, and are asserted
-- rather than assumed:
--
--   a. a pinned search_path, so a caller cannot shadow a referenced object
--      with one in a schema they control;
--   b. EXECUTE granted to phew_api only, never PUBLIC;
--   c. no dynamic SQL built from caller input.
--
-- (c) is true by construction for all of them: the only EXECUTE of dynamic SQL
-- anywhere in these migrations is `ensure_chain_events_partition`, whose
-- format() arguments derive from `date_trunc` on a timestamptz, not from a
-- string. It is also not granted to phew_api.

--------------------------------------------------------------------------------
-- 4. verification — this migration fails rather than installing a false sense
--    of isolation
--------------------------------------------------------------------------------
DO $v$
DECLARE
  r record;
  bad text;
BEGIN
  -- 4a. the login role's own attributes
  SELECT * INTO r FROM pg_roles WHERE rolname = 'phew_api_login';
  IF r IS NULL                 THEN RAISE EXCEPTION 'phew_api_login missing'; END IF;
  IF NOT r.rolcanlogin         THEN RAISE EXCEPTION 'phew_api_login cannot log in'; END IF;
  IF r.rolsuper                THEN RAISE EXCEPTION 'phew_api_login is SUPERUSER'; END IF;
  IF r.rolbypassrls            THEN RAISE EXCEPTION 'phew_api_login has BYPASSRLS'; END IF;
  IF r.rolcreaterole           THEN RAISE EXCEPTION 'phew_api_login has CREATEROLE'; END IF;
  IF r.rolcreatedb             THEN RAISE EXCEPTION 'phew_api_login has CREATEDB'; END IF;
  IF r.rolinherit              THEN RAISE EXCEPTION 'phew_api_login inherits implicitly; it must require SET ROLE'; END IF;
  IF r.rolreplication          THEN RAISE EXCEPTION 'phew_api_login has REPLICATION'; END IF;

  -- 4b. phew_api itself
  SELECT * INTO r FROM pg_roles WHERE rolname = 'phew_api';
  IF r.rolsuper OR r.rolbypassrls OR r.rolcanlogin THEN
    RAISE EXCEPTION 'phew_api must be NOLOGIN, non-super, NOBYPASSRLS';
  END IF;

  -- 4c. the escape surface: phew_api_login may be a member of phew_api ONLY
  SELECT string_agg(g.rolname, ', ') INTO bad
  FROM pg_auth_members m
  JOIN pg_roles g ON g.oid = m.roleid
  JOIN pg_roles u ON u.oid = m.member
  WHERE u.rolname = 'phew_api_login' AND g.rolname <> 'phew_api';
  IF bad IS NOT NULL THEN
    RAISE EXCEPTION 'phew_api_login is a member of %, so SET ROLE can escape', bad;
  END IF;

  -- and phew_api must be a member of nothing
  SELECT string_agg(g.rolname, ', ') INTO bad
  FROM pg_auth_members m
  JOIN pg_roles g ON g.oid = m.roleid
  JOIN pg_roles u ON u.oid = m.member
  WHERE u.rolname = 'phew_api';
  IF bad IS NOT NULL THEN
    RAISE EXCEPTION 'phew_api is a member of %, which widens the escape surface', bad;
  END IF;

  -- 4d. neither role may own anything in public: an owner bypasses RLS on its
  -- own tables, which would make the policies decorative.
  SELECT string_agg(c.relname, ', ') INTO bad
  FROM pg_class c
  JOIN pg_namespace n ON n.oid = c.relnamespace
  JOIN pg_roles o ON o.oid = c.relowner
  WHERE n.nspname = 'public' AND o.rolname IN ('phew_api', 'phew_api_login');
  IF bad IS NOT NULL THEN
    RAISE EXCEPTION 'runtime roles own relations (%); owners bypass RLS', bad;
  END IF;

  SELECT string_agg(p.proname, ', ') INTO bad
  FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace
  JOIN pg_roles o ON o.oid = p.proowner
  WHERE n.nspname = 'public' AND o.rolname IN ('phew_api', 'phew_api_login');
  IF bad IS NOT NULL THEN
    RAISE EXCEPTION 'runtime roles own functions (%)', bad;
  END IF;

  SELECT string_agg(n.nspname, ', ') INTO bad
  FROM pg_namespace n JOIN pg_roles o ON o.oid = n.nspowner
  WHERE o.rolname IN ('phew_api', 'phew_api_login');
  IF bad IS NOT NULL THEN
    RAISE EXCEPTION 'runtime roles own schemas (%)', bad;
  END IF;

  -- 4e. no CREATE on public, so the runtime cannot define a shadowing object
  IF has_schema_privilege('phew_api_login', 'public', 'CREATE')
     OR has_schema_privilege('phew_api', 'public', 'CREATE') THEN
    RAISE EXCEPTION 'runtime roles have CREATE on public';
  END IF;

  -- 4f. set_config must stay unreachable (0005), or app.wallet is forgeable
  IF has_function_privilege('phew_api', 'pg_catalog.set_config(text,text,boolean)', 'EXECUTE')
     OR has_function_privilege('phew_api_login', 'pg_catalog.set_config(text,text,boolean)', 'EXECUTE') THEN
    RAISE EXCEPTION 'a runtime role can call set_config and could overwrite app.wallet';
  END IF;

  -- 4g. every SECURITY DEFINER function in public must pin search_path and
  --     must not be executable by PUBLIC
  FOR r IN
    SELECT p.proname,
           p.proconfig,
           has_function_privilege('public', p.oid, 'EXECUTE') AS public_exec
    FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace
    WHERE n.nspname = 'public' AND p.prosecdef
  LOOP
    IF r.proconfig IS NULL
       OR NOT EXISTS (SELECT 1 FROM unnest(r.proconfig) c WHERE c LIKE 'search_path=%') THEN
      RAISE EXCEPTION
        'SECURITY DEFINER function %() has no pinned search_path', r.proname;
    END IF;
    IF r.public_exec THEN
      RAISE EXCEPTION
        'SECURITY DEFINER function %() is EXECUTEable by PUBLIC', r.proname;
    END IF;
  END LOOP;

  RAISE NOTICE 'runtime role isolation verified: phew_api_login can log in, owns nothing, inherits nothing, and can SET ROLE only to phew_api';
END
$v$;

COMMIT;

-- ============================================================================
-- DEPLOYMENT NOTES — the part no migration can enforce
-- ============================================================================
-- 1. The runtime pool connects as phew_api_login and issues `SET ROLE phew_api`
--    once per connection (or relies on withAuthenticatedTx's SET LOCAL ROLE).
-- 2. Migrations run as the OWNER, from a separate credential that the running
--    service never holds. `phew_migrator` documents the split; grant it
--    ownership-equivalent rights in your provisioning, not here.
-- 3. The owner password must not appear in the service's environment.
-- 4. On Supabase, `postgres` is the owner and `service_role` bypasses RLS.
--    NEITHER may be used by the request path. The indexer is the only component
--    with a legitimate claim to broad write access, and it should have its own
--    credential distinct from both the API and the migrator.
-- ============================================================================
