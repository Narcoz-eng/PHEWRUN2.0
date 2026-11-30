-- Adversarial tests for runtime role isolation (0006).
--
-- These run as the OWNER and assert properties of the roles. The companion
-- test that actually CONNECTS as phew_api_login and tries to escape is
-- src/auth/runtime-role.test.ts — a privilege check you assert from the owner
-- session is not the same as one you attempt from the restricted session.

\set ON_ERROR_STOP on

-- R1: the login role's attributes
DO $$
DECLARE r record;
BEGIN
  SELECT * INTO r FROM pg_roles WHERE rolname='phew_api_login';
  IF r IS NULL THEN RAISE EXCEPTION 'R1 FAIL: phew_api_login does not exist'; END IF;
  IF NOT r.rolcanlogin THEN RAISE EXCEPTION 'R1 FAIL: cannot log in'; END IF;
  IF r.rolsuper THEN RAISE EXCEPTION 'R1 FAIL: SUPERUSER'; END IF;
  IF r.rolbypassrls THEN RAISE EXCEPTION 'R1 FAIL: BYPASSRLS'; END IF;
  IF r.rolcreaterole THEN RAISE EXCEPTION 'R1 FAIL: CREATEROLE'; END IF;
  IF r.rolcreatedb THEN RAISE EXCEPTION 'R1 FAIL: CREATEDB'; END IF;
  IF r.rolinherit THEN RAISE EXCEPTION 'R1 FAIL: inherits implicitly'; END IF;
  IF r.rolreplication THEN RAISE EXCEPTION 'R1 FAIL: REPLICATION'; END IF;
  RAISE NOTICE 'R1 PASS: phew_api_login is LOGIN, non-super, NOBYPASSRLS, NOINHERIT';
END $$;

-- R2: the escape surface is exactly one role
DO $$
DECLARE bad text;
BEGIN
  SELECT string_agg(g.rolname, ', ') INTO bad
  FROM pg_auth_members m
  JOIN pg_roles g ON g.oid=m.roleid
  JOIN pg_roles u ON u.oid=m.member
  WHERE u.rolname='phew_api_login' AND g.rolname <> 'phew_api';
  IF bad IS NOT NULL THEN
    RAISE EXCEPTION 'R2 FAIL: phew_api_login can SET ROLE to %', bad;
  END IF;
  SELECT string_agg(g.rolname, ', ') INTO bad
  FROM pg_auth_members m
  JOIN pg_roles g ON g.oid=m.roleid
  JOIN pg_roles u ON u.oid=m.member
  WHERE u.rolname='phew_api';
  IF bad IS NOT NULL THEN
    RAISE EXCEPTION 'R2 FAIL: phew_api is itself a member of %', bad;
  END IF;
  RAISE NOTICE 'R2 PASS: SET ROLE can reach phew_api and nothing else';
END $$;

-- R3: the runtime roles own nothing (owners bypass RLS on their own tables)
DO $$
DECLARE bad text;
BEGIN
  SELECT string_agg(c.relname, ', ') INTO bad
  FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace
  JOIN pg_roles o ON o.oid=c.relowner
  WHERE n.nspname='public' AND o.rolname IN ('phew_api','phew_api_login');
  IF bad IS NOT NULL THEN RAISE EXCEPTION 'R3 FAIL: owns relations %', bad; END IF;

  SELECT string_agg(p.proname, ', ') INTO bad
  FROM pg_proc p JOIN pg_namespace n ON n.oid=p.pronamespace
  JOIN pg_roles o ON o.oid=p.proowner
  WHERE n.nspname='public' AND o.rolname IN ('phew_api','phew_api_login');
  IF bad IS NOT NULL THEN RAISE EXCEPTION 'R3 FAIL: owns functions %', bad; END IF;

  IF has_schema_privilege('phew_api_login','public','CREATE') THEN
    RAISE EXCEPTION 'R3 FAIL: phew_api_login has CREATE on public';
  END IF;
  RAISE NOTICE 'R3 PASS: runtime roles own nothing and cannot CREATE in public';
END $$;

-- R4: set_config stays unreachable, so app.wallet cannot be forged
DO $$
BEGIN
  IF has_function_privilege('phew_api','pg_catalog.set_config(text,text,boolean)','EXECUTE')
     OR has_function_privilege('phew_api_login','pg_catalog.set_config(text,text,boolean)','EXECUTE') THEN
    RAISE EXCEPTION 'R4 FAIL: a runtime role can call set_config';
  END IF;
  RAISE NOTICE 'R4 PASS: set_config unreachable by both runtime roles';
END $$;

-- R5: every SECURITY DEFINER function pins search_path and is not PUBLIC-executable
DO $$
DECLARE r record; n int := 0;
BEGIN
  FOR r IN
    SELECT p.oid, p.proname, p.proconfig,
           has_function_privilege('public', p.oid, 'EXECUTE') AS public_exec,
           pg_get_userbyid(p.proowner) AS owner
    FROM pg_proc p JOIN pg_namespace ns ON ns.oid=p.pronamespace
    WHERE ns.nspname='public' AND p.prosecdef
  LOOP
    n := n + 1;
    IF r.proconfig IS NULL
       OR NOT EXISTS (SELECT 1 FROM unnest(r.proconfig) c WHERE c LIKE 'search_path=%') THEN
      RAISE EXCEPTION 'R5 FAIL: %() has no pinned search_path', r.proname;
    END IF;
    IF r.public_exec THEN
      RAISE EXCEPTION 'R5 FAIL: %() is EXECUTEable by PUBLIC', r.proname;
    END IF;
    IF r.owner IN ('phew_api','phew_api_login') THEN
      RAISE EXCEPTION 'R5 FAIL: %() is owned by a runtime role, so DEFINER grants nothing extra but also protects nothing', r.proname;
    END IF;
  END LOOP;
  IF n = 0 THEN RAISE EXCEPTION 'R5 FAIL: no SECURITY DEFINER functions found; 0005 did not apply'; END IF;
  RAISE NOTICE 'R5 PASS: % SECURITY DEFINER functions, all with pinned search_path, none PUBLIC-executable, none owned by a runtime role', n;
END $$;

-- R6: begin_session specifically — the function that installs identity
DO $$
DECLARE src text; cfg text[];
BEGIN
  SELECT p.prosrc, p.proconfig INTO src, cfg
  FROM pg_proc p JOIN pg_namespace n ON n.oid=p.pronamespace
  WHERE n.nspname='public' AND p.proname='begin_session';
  IF src IS NULL THEN RAISE EXCEPTION 'R6 FAIL: begin_session missing'; END IF;

  -- no dynamic SQL at all: no EXECUTE of a constructed string
  IF upper(src) LIKE '%EXECUTE FORMAT%' OR upper(src) LIKE '%EXECUTE ''%'
     OR upper(src) LIKE '%EXECUTE (%' THEN
    RAISE EXCEPTION 'R6 FAIL: begin_session contains dynamic SQL';
  END IF;
  -- it must refuse a second identity
  IF src NOT LIKE '%already established%' THEN
    RAISE EXCEPTION 'R6 FAIL: begin_session does not guard against re-establishing identity';
  END IF;
  -- and it must resolve the wallet itself rather than accept one
  IF src NOT LIKE '%resolve_session%' THEN
    RAISE EXCEPTION 'R6 FAIL: begin_session does not resolve the session itself';
  END IF;
  IF NOT EXISTS (SELECT 1 FROM unnest(cfg) c WHERE c = 'search_path=public, pg_temp') THEN
    RAISE EXCEPTION 'R6 FAIL: begin_session search_path is % , expected "public, pg_temp"', cfg;
  END IF;
  RAISE NOTICE 'R6 PASS: begin_session has no dynamic SQL, pins search_path, resolves identity itself, write-once';
END $$;

-- R7: migration credentials are separate from runtime credentials
DO $$
BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname='phew_migrator') THEN
    RAISE EXCEPTION 'R7 FAIL: phew_migrator marker role missing';
  END IF;
  IF EXISTS (
    SELECT 1 FROM pg_auth_members m
    JOIN pg_roles g ON g.oid=m.roleid JOIN pg_roles u ON u.oid=m.member
    WHERE u.rolname='phew_api_login' AND g.rolname='phew_migrator') THEN
    RAISE EXCEPTION 'R7 FAIL: the runtime login is a member of the migrator role';
  END IF;
  RAISE NOTICE 'R7 PASS: migrator role exists and the runtime login is not a member of it';
END $$;

-- R8: the owner still owns the tables (control — otherwise R3 passes vacuously)
DO $$
DECLARE n int;
BEGIN
  SELECT count(*) INTO n
  FROM pg_class c JOIN pg_namespace ns ON ns.oid=c.relnamespace
  WHERE ns.nspname='public' AND c.relkind IN ('r','p');
  IF n < 20 THEN RAISE EXCEPTION 'R8 FAIL: only % tables in public; schema not applied', n; END IF;
  RAISE NOTICE 'R8 PASS: % tables exist and none are owned by a runtime role', n;
END $$;
