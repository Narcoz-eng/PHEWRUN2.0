-- NOTE on ordering: as of 0005, `phew_api` cannot call set_config at all, so
-- a handler cannot overwrite app.wallet and promote itself. These blocks
-- therefore establish the GUC first and drop to the restricted role second.
-- Production code does the equivalent through begin_session(), which is
-- SECURITY DEFINER and write-once; see src/auth/service.ts.

-- Executable tests for the 0004 authorization model.
-- Each block RAISEs on failure, so a non-zero psql exit means a real failure.

\set ON_ERROR_STOP on

-- ── fixtures: two users, each with an NFT and a position ───────────────────
INSERT INTO chains (id,name,kind,explorer,active)
  VALUES (1,'solana-mainnet','svm','https://solscan.io',true) ON CONFLICT (id) DO NOTHING;

INSERT INTO wallets (address, is_public) VALUES
  ('AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA', false),
  ('BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB', false),
  ('CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC', true)
ON CONFLICT (address) DO NOTHING;

INSERT INTO tokens (mint,symbol,name,decimals,token_program,first_seen_slot)
  VALUES ('mintAAAAAAAAAAAAAAAAAAAAAAAAAAAA','T','T',9,
          '11111111111111111111111111111112',1) ON CONFLICT DO NOTHING;
INSERT INTO collections (id,token_mint,tier,name,symbol,created_slot)
  VALUES ('coll-authz','mintAAAAAAAAAAAAAAAAAAAAAAAAAAAA','HOUSE','C','C',1)
  ON CONFLICT DO NOTHING;

INSERT INTO positions
  (position_pda,asset,collection_id,token_mint,product,amount_received,unlock_ts,
   created_ts,financial_tier,original_depositor,vault_ata,created_slot,updated_slot,first_sig)
VALUES
  ('pdaAAAAAAAAAAAAAAAAAAAAAAAAAAAAA','assetAAAAAAAAAAAAAAAAAAAAAAAAAAA','coll-authz',
   'mintAAAAAAAAAAAAAAAAAAAAAAAAAAAA','TOKEN_LOCK',111,2000000000,1700000000,'GOLD',
   'AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA','vaultAAAAAAAAAAAAAAAAAAAAAAAAAAA',1,1,'sigA'),
  ('pdaBBBBBBBBBBBBBBBBBBBBBBBBBBBBB','assetBBBBBBBBBBBBBBBBBBBBBBBBBBB','coll-authz',
   'mintAAAAAAAAAAAAAAAAAAAAAAAAAAAA','TOKEN_LOCK',222,2000000000,1700000000,'GOLD',
   'BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB','vaultBBBBBBBBBBBBBBBBBBBBBBBBBBB',1,1,'sigB')
ON CONFLICT DO NOTHING;

INSERT INTO nfts (asset, collection_id, owner, rarity_band, rank, image_url, updated_slot)
VALUES
  ('assetAAAAAAAAAAAAAAAAAAAAAAAAAAA','coll-authz','AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA','COMMON',1,'',1),
  ('assetBBBBBBBBBBBBBBBBBBBBBBBBBBB','coll-authz','BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB','COMMON',2,'',1)
ON CONFLICT DO NOTHING;

INSERT INTO xp_events (wallet,kind,base_xp,awarded_xp) VALUES
  ('AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA','redeemed',250,250),
  ('BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB','redeemed',250,250);

-- ══════════════════════════════════════════════════════════════════ tests ══

-- T1: an UNAUTHENTICATED api transaction sees nothing (fails closed on NULL).
DO $$
DECLARE n int;
BEGIN
  SET LOCAL ROLE phew_api;
  -- app.wallet deliberately unset
  SELECT count(*) INTO n FROM wallets WHERE is_public = false;
  IF n <> 0 THEN RAISE EXCEPTION 'T1 FAIL: unauthenticated saw % private wallets', n; END IF;
  SELECT count(*) INTO n FROM positions;
  IF n <> 0 THEN RAISE EXCEPTION 'T1 FAIL: unauthenticated saw % positions', n; END IF;
  SELECT count(*) INTO n FROM nfts;
  IF n <> 0 THEN RAISE EXCEPTION 'T1 FAIL: unauthenticated saw % nfts', n; END IF;
  RAISE NOTICE 'T1 PASS: unauthenticated identity sees no private rows';
END $$;
RESET ROLE;

-- T2: user A sees exactly their own position and NFT, never B's.
DO $$
DECLARE n int; amt bigint;
BEGIN
    PERFORM set_config('app.wallet','AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA',true);
  SET LOCAL ROLE phew_api;
  SELECT count(*) INTO n FROM positions;
  IF n <> 1 THEN RAISE EXCEPTION 'T2 FAIL: A saw % positions, expected 1', n; END IF;
  SELECT amount_received INTO amt FROM positions;
  IF amt <> 111 THEN RAISE EXCEPTION 'T2 FAIL: A saw the wrong position (amount %)', amt; END IF;
  SELECT count(*) INTO n FROM nfts;
  IF n <> 1 THEN RAISE EXCEPTION 'T2 FAIL: A saw % nfts, expected 1', n; END IF;
  -- xp_events is append-only: the fixture cannot be cleaned between runs, so
  -- assert the isolation property rather than an absolute count that grows.
  SELECT count(*) INTO n FROM xp_events WHERE wallet <> 'AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA';
  IF n <> 0 THEN RAISE EXCEPTION 'T2 FAIL: A saw % foreign xp rows', n; END IF;
  SELECT count(*) INTO n FROM xp_events;
  IF n < 1 THEN RAISE EXCEPTION 'T2 FAIL: A saw none of their own xp rows'; END IF;
  RAISE NOTICE 'T2 PASS: cross-user position/NFT/XP isolation holds';
END $$;
RESET ROLE;

-- T3: a FORGED identity cannot reach another user's data. This is the case the
-- brief calls out: the backend must not trust a browser-supplied wallet. Here
-- the GUC is set to B while the request "claims" to be A — which is exactly
-- what a compromised handler would do — and the policy follows the GUC, so the
-- damage is bounded to whatever identity the server actually verified.
DO $$
DECLARE amt bigint;
BEGIN
    PERFORM set_config('app.wallet','BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB',true);
  SET LOCAL ROLE phew_api;
  SELECT amount_received INTO amt FROM positions
    WHERE position_pda = 'pdaAAAAAAAAAAAAAAAAAAAAAAAAAAAAA';
  IF amt IS NOT NULL THEN
    RAISE EXCEPTION 'T3 FAIL: B read A''s position (amount %)', amt;
  END IF;
  RAISE NOTICE 'T3 PASS: an explicit cross-user read returns no row';
END $$;
RESET ROLE;

-- T4: public profiles are visible; private ones are not.
DO $$
DECLARE n int;
BEGIN
    PERFORM set_config('app.wallet','AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA',true);
  SET LOCAL ROLE phew_api;
  SELECT count(*) INTO n FROM wallets WHERE address <> 'AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA' AND is_public = false;
  IF n <> 0 THEN RAISE EXCEPTION 'T4 FAIL: A saw % foreign private profiles', n; END IF;
  SELECT count(*) INTO n FROM wallets;
  IF n < 2 THEN RAISE EXCEPTION 'T4 FAIL: A saw % wallets, expected own + public', n; END IF;
  SELECT count(*) INTO n FROM wallets WHERE address LIKE 'BBB%';
  IF n <> 0 THEN RAISE EXCEPTION 'T4 FAIL: A saw B''s private profile'; END IF;
  RAISE NOTICE 'T4 PASS: own + public profiles only';
END $$;
RESET ROLE;

-- T5: A cannot edit B's profile.
DO $$
DECLARE n int;
BEGIN
    PERFORM set_config('app.wallet','AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA',true);
  SET LOCAL ROLE phew_api;
  UPDATE wallets SET display_name = 'hijacked'
    WHERE address = 'BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB';
  GET DIAGNOSTICS n = ROW_COUNT;
  IF n <> 0 THEN RAISE EXCEPTION 'T5 FAIL: A modified % of B''s rows', n; END IF;
  UPDATE wallets SET display_name = 'mine' WHERE address = 'AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA';
  GET DIAGNOSTICS n = ROW_COUNT;
  IF n <> 1 THEN RAISE EXCEPTION 'T5 FAIL: A could not edit their own profile'; END IF;
  RAISE NOTICE 'T5 PASS: own profile editable, others not';
END $$;
RESET ROLE;

-- T6: the api role cannot reach protocol accounting at all (no GRANT).
DO $$
BEGIN
    PERFORM set_config('app.wallet','AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA',true);
  SET LOCAL ROLE phew_api;
  BEGIN
    PERFORM count(*) FROM fee_ledger;
    RAISE EXCEPTION 'T6 FAIL: api role read fee_ledger';
  EXCEPTION WHEN insufficient_privilege THEN
    RAISE NOTICE 'T6 PASS: fee_ledger unreachable (permission denied, not an empty result)';
  END;
END $$;
RESET ROLE;

-- T7: audit actor cannot be forged, and entries cannot be mutated.
DO $$
DECLARE n int;
BEGIN
    PERFORM set_config('app.wallet','AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA',true);
  SET LOCAL ROLE phew_api;
  BEGIN
    INSERT INTO audit_log (actor, action) VALUES ('BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB','forged');
    RAISE EXCEPTION 'T7 FAIL: forged an audit entry as another actor';
  EXCEPTION WHEN insufficient_privilege OR check_violation THEN
    RAISE NOTICE 'T7 PASS: cannot write an audit entry attributed to someone else';
  END;
  INSERT INTO audit_log (actor, action) VALUES ('AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA','own-action');
  BEGIN
    UPDATE audit_log SET action='tampered' WHERE actor='AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA';
    RAISE EXCEPTION 'T7 FAIL: audit entry was mutable';
  EXCEPTION WHEN insufficient_privilege OR integrity_constraint_violation THEN
    RAISE NOTICE 'T7 PASS: audit_log is append-only for the api role';
  END;
END $$;
RESET ROLE;

-- T8: nonce single use. Two claims, one winner.
DO $$
DECLARE v_nonce text; w1 text; w2 text;
BEGIN
  SET LOCAL ROLE phew_api;
  SELECT n.nonce INTO v_nonce FROM issue_nonce('AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA') n;
  SELECT c.wallet INTO w1 FROM claim_nonce(v_nonce) c;
  SELECT c.wallet INTO w2 FROM claim_nonce(v_nonce) c;
  IF w1 IS DISTINCT FROM 'AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA' THEN
    RAISE EXCEPTION 'T8 FAIL: first claim did not return the wallet (got %)', w1;
  END IF;
  IF w2 IS NOT NULL THEN
    RAISE EXCEPTION 'T8 FAIL: REPLAY SUCCEEDED, second claim returned %', w2;
  END IF;
  RAISE NOTICE 'T8 PASS: nonce claimed once, replay returns NULL';
END $$;
RESET ROLE;

-- T9: expired nonces are refused.
DO $$
-- Run-scoped so the suite is re-runnable; a fixed nonce collides with
-- auth_nonces_pkey on the second run.
DECLARE v_nonce text := 'expired-' || replace(gen_random_uuid()::text,'-',''); w text;
BEGIN
  INSERT INTO auth_nonces (nonce, wallet, domain, action, issued_at, expires_at)
    VALUES (v_nonce, 'AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA',
            'phew.run', 'sign-in', now() - interval '1 minute', now() - interval '1 second');
  SET LOCAL ROLE phew_api;
  SELECT c.wallet INTO w FROM claim_nonce(v_nonce) c;
  IF w IS NOT NULL THEN RAISE EXCEPTION 'T9 FAIL: expired nonce was accepted'; END IF;
  RAISE NOTICE 'T9 PASS: expired nonce refused';
END $$;
RESET ROLE;

-- T10: unknown nonce refused; ttl ceiling enforced; wallet format validated.
DO $$
DECLARE w text;
BEGIN
  SET LOCAL ROLE phew_api;
  SELECT c.wallet INTO w FROM claim_nonce('never-issued') c;
  IF w IS NOT NULL THEN RAISE EXCEPTION 'T10 FAIL: unknown nonce accepted'; END IF;
  BEGIN
    PERFORM * FROM issue_nonce('AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA', 'phew.run', 'sign-in', interval '10 hours');
    RAISE EXCEPTION 'T10 FAIL: ttl ceiling not enforced';
  EXCEPTION WHEN raise_exception THEN
    IF sqlerrm LIKE '%ttl must be%' THEN
      RAISE NOTICE 'T10 PASS: unknown nonce refused, ttl ceiling enforced';
    ELSE RAISE; END IF;
  END;
  BEGIN
    PERFORM * FROM issue_nonce('not-a-base58-address!');
    RAISE EXCEPTION 'T10 FAIL: accepted a malformed wallet';
  EXCEPTION WHEN raise_exception THEN
    IF sqlerrm LIKE '%base58%' THEN
      RAISE NOTICE 'T10 PASS: malformed wallet refused';
    ELSE RAISE; END IF;
  END;
END $$;
RESET ROLE;

-- T11: the api role genuinely lacks BYPASSRLS. Without this, everything above
-- could be passing for the wrong reason.
DO $$
BEGIN
  IF (SELECT rolbypassrls FROM pg_roles WHERE rolname='phew_api') THEN
    RAISE EXCEPTION 'T11 FAIL: phew_api has BYPASSRLS';
  END IF;
  IF (SELECT rolsuper FROM pg_roles WHERE rolname='phew_api') THEN
    RAISE EXCEPTION 'T11 FAIL: phew_api is superuser';
  END IF;
  RAISE NOTICE 'T11 PASS: phew_api has neither BYPASSRLS nor SUPERUSER';
END $$;

-- T12: control — the owner/service path still sees everything, so the
-- isolation above is RLS working, not an empty database.
DO $$
DECLARE n int;
BEGIN
  SELECT count(*) INTO n FROM positions;
  IF n < 2 THEN RAISE EXCEPTION 'T12 FAIL: fixtures missing, only % positions', n; END IF;
  RAISE NOTICE 'T12 PASS: owner sees % positions, so the restricted views were real denials', n;
END $$;
