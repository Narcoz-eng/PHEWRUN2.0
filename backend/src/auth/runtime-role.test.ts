/**
 * Runtime role isolation, tested from the restricted connection itself.
 *
 * The distinction this file exists to make: asserting `rolbypassrls = false`
 * from an owner session tells you what the catalog says. Opening a connection
 * AS `phew_api_login` and then trying to escape tells you what actually
 * happens. Only the second is evidence.
 *
 * Requires DATABASE_URL (owner, to provision) with 0000-0006 applied.
 *   npm run test:role
 */

import { after, before, describe, it } from 'node:test';
import assert from 'node:assert/strict';
import postgres from 'postgres';
import { randomBytes } from 'node:crypto';

import { newWallet } from './testkeys.ts';
import { issueNonce, verifyAndCreateSession, withAuthenticatedTx } from './service.ts';

const URL = process.env.DATABASE_URL;
if (!URL) {
  console.error('DATABASE_URL is not set. Requires a real Postgres with 0000-0006 applied.');
  process.exit(1);
}

/** Owner connection, used only to provision and to assert controls. */
const owner = postgres(URL, { max: 4, onnotice: () => {} });

/** The restricted runtime connection — what production would actually use. */
let api: postgres.Sql;
const RUNTIME_PASSWORD = randomBytes(24).toString('base64url');

/** Assert a statement fails, and that it fails for the right reason. */
async function denied(fn: () => Promise<unknown>, match: RegExp, label: string) {
  try {
    await fn();
  } catch (e) {
    const msg = String((e as Error).message);
    assert.match(msg, match, `${label}: wrong error -> ${msg}`);
    return msg;
  }
  assert.fail(`${label}: SUCCEEDED but must be denied`);
}

before(async () => {
  const roles = await owner<{ rolname: string }[]>`
    SELECT rolname FROM pg_roles WHERE rolname IN ('phew_api', 'phew_api_login')`;
  assert.equal(roles.length, 2, 'apply 0004 and 0006 first');

  // The migration deliberately sets no password (a migration file lives in
  // git). Provision one here, for this test only.
  await owner.unsafe(`ALTER ROLE phew_api_login WITH PASSWORD '${RUNTIME_PASSWORD}'`);

  const u = new URL_(URL!);
  u.username = 'phew_api_login';
  u.password = RUNTIME_PASSWORD;
  api = postgres(u.toString(), { max: 4, onnotice: () => {} });
});

after(async () => {
  await api?.end();
  // Leave no usable credential behind.
  await owner.unsafe('ALTER ROLE phew_api_login WITH PASSWORD NULL').catch(() => {});
  await owner.end();
});

// Node's URL, aliased so the DATABASE_URL constant above keeps its name.
const URL_ = globalThis.URL;

describe('the connection really is the restricted role', () => {
  it('authenticates as phew_api_login, not as an owner', async () => {
    const r = await api<{ cu: string; su: string; su_is_super: boolean }[]>`
      SELECT current_user AS cu, session_user AS su,
             (SELECT rolsuper FROM pg_roles WHERE rolname = session_user) AS su_is_super`;
    assert.equal(r[0]!.cu, 'phew_api_login');
    assert.equal(r[0]!.su, 'phew_api_login');
    assert.equal(r[0]!.su_is_super, false, 'the session user must not be a superuser');
  });

  it('has no BYPASSRLS and is not a superuser', async () => {
    const r = await api<{ a: boolean; b: boolean }[]>`
      SELECT rolbypassrls AS a, rolsuper AS b FROM pg_roles WHERE rolname = current_user`;
    assert.equal(r[0]!.a, false);
    assert.equal(r[0]!.b, false);
  });

  it('can SET ROLE phew_api and nothing else', async () => {
    await api.begin(async (tx) => {
      await tx`SET LOCAL ROLE phew_api`;
      const r = await tx<{ cu: string }[]>`SELECT current_user AS cu`;
      assert.equal(r[0]!.cu, 'phew_api');
    });

    // The owner. This is the escape the whole migration exists to prevent.
    const ownerName = (await owner<{ u: string }[]>`SELECT current_user AS u`)[0]!.u;
    await denied(() => api.unsafe(`SET ROLE "${ownerName}"`),
      /permission denied|must be a member/i, `SET ROLE ${ownerName}`);
    await denied(() => api.unsafe('SET ROLE postgres'),
      /permission denied|must be a member|does not exist/i, 'SET ROLE postgres');
  });

  it('RESET ROLE returns to phew_api_login, NOT to an owner', async () => {
    // The specific attack: a compromised handler escaping back to the
    // privileged role the connection was opened with. With a dedicated login
    // role there is nothing above it to return to.
    await api.begin(async (tx) => {
      await tx`SET LOCAL ROLE phew_api`;
      await tx`RESET ROLE`;
      const r = await tx<{ cu: string; su: boolean }[]>`
        SELECT current_user AS cu,
               (SELECT rolsuper FROM pg_roles WHERE rolname = current_user) AS su`;
      assert.equal(r[0]!.cu, 'phew_api_login', 'RESET ROLE must land on the login role');
      assert.equal(r[0]!.su, false);
    });
  });
});

describe('a compromised handler cannot escalate', () => {
  it('cannot become a table owner', async () => {
    await denied(() => api`ALTER TABLE public.positions OWNER TO phew_api_login`,
      /must be owner|permission denied/i, 'ALTER TABLE OWNER TO');
  });

  it('cannot disable or bypass RLS', async () => {
    await denied(() => api`ALTER TABLE public.positions DISABLE ROW LEVEL SECURITY`,
      /must be owner|permission denied/i, 'DISABLE ROW LEVEL SECURITY');
    await denied(() => api`ALTER TABLE public.positions NO FORCE ROW LEVEL SECURITY`,
      /must be owner|permission denied/i, 'NO FORCE RLS');
    await denied(() => api`CREATE POLICY escape ON public.positions FOR SELECT USING (true)`,
      /must be owner|permission denied/i, 'CREATE POLICY');
    await denied(() => api`ALTER ROLE phew_api_login BYPASSRLS`,
      /permission denied|must be superuser/i, 'grant itself BYPASSRLS');
  });

  it('cannot create objects that would shadow referenced ones', async () => {
    await denied(() => api`CREATE TABLE public.shadow (x int)`,
      /permission denied/i, 'CREATE TABLE in public');
    await denied(() => api`CREATE SCHEMA evil`,
      /permission denied/i, 'CREATE SCHEMA');
    await denied(() => api`CREATE OR REPLACE FUNCTION public.current_wallet() RETURNS text
                           LANGUAGE sql AS $$ SELECT 'anyone' $$`,
      /permission denied|must be owner/i, 'redefine current_wallet()');
  });

  it('cannot change the authenticated wallet', async () => {
    // Each attempt in its own transaction: a permission error aborts the whole
    // transaction, so a wrapper that then commits would rethrow at COMMIT and
    // mask which statement actually failed. The abort is correct fail-closed
    // behaviour.
    await denied(
      () => api.begin(async (tx) => {
        await tx`SET LOCAL ROLE phew_api`;
        await tx`SELECT set_config('app.wallet', 'AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA', true)`;
      }),
      /permission denied/i, 'set_config as phew_api');

    await denied(() => api`SELECT set_config('app.wallet', 'x', true)`,
      /permission denied/i, 'set_config as phew_api_login');
  });

  it('cannot grant itself privileges or create roles', async () => {
    await denied(() => api`GRANT ALL ON public.fee_ledger TO phew_api_login`,
      /permission denied|must be owner/i, 'self-grant on fee_ledger');
    await denied(() => api`CREATE ROLE sneaky LOGIN SUPERUSER`,
      /permission denied/i, 'CREATE ROLE');
    await denied(() => api`ALTER ROLE phew_api_login SUPERUSER`,
      /permission denied|must be superuser/i, 'self-promote to superuser');
  });

  it('cannot read privileged fee or reconciliation tables', async () => {
    for (const t of ['fee_ledger', 'reconciliation_runs', 'generation_commitments',
                     'indexer_state', 'slot_gaps', 'auth_nonces', 'auth_sessions']) {
      await denied(() => api.unsafe(`SELECT count(*) FROM public.${t}`),
        /permission denied/i, `read ${t}`);
    }
  });

  it('cannot read or modify another user\'s positions', async () => {
    const alice = newWallet();
    const bob = newWallet();
    for (const w of [alice, bob]) {
      await owner`INSERT INTO wallets (address, is_public) VALUES (${w.address}, false)
                  ON CONFLICT (address) DO NOTHING`;
    }
    // Sign in as Alice through the real flow, on the OWNER connection (that is
    // what the auth service uses today), then act on the RUNTIME connection.
    const n = await issueNonce(owner, alice.address);
    const s = await verifyAndCreateSession(owner, {
      wallet: alice.address, nonce: n.nonce, signature: alice.sign(n.message),
    });

    const visible = await withAuthenticatedTx(api, s.token, async (tx) => {
      const rows = await tx<{ address: string }[]>`
        SELECT address FROM wallets WHERE address IN (${alice.address}, ${bob.address})`;
      return rows.map((r) => r.address);
    });
    assert.deepEqual(visible, [alice.address],
      'from the RUNTIME connection, Alice must see only her own private row');

    const changed = await withAuthenticatedTx(api, s.token, async (tx) => {
      const r = await tx`UPDATE wallets SET display_name = 'hijacked' WHERE address = ${bob.address}`;
      return r.count;
    });
    assert.equal(changed, 0, 'must not modify another wallet');
  });

  it('still cannot reach fee_ledger even with a valid session', async () => {
    const w = newWallet();
    const n = await issueNonce(owner, w.address);
    const s = await verifyAndCreateSession(owner, {
      wallet: w.address, nonce: n.nonce, signature: w.sign(n.message),
    });
    await assert.rejects(
      () => withAuthenticatedTx(api, s.token, async (tx) => tx`SELECT count(*) FROM fee_ledger`),
      /permission denied/i, 'authenticated does not mean privileged');
  });
});

describe('the whole auth flow works on the restricted connection', () => {
  it('issues, verifies and uses a session end-to-end as phew_api_login', async () => {
    // The containment is worthless if it also breaks the product. This proves
    // the restricted role can do everything the API legitimately needs.
    const w = newWallet();
    await owner`INSERT INTO wallets (address, is_public) VALUES (${w.address}, false)
                ON CONFLICT (address) DO NOTHING`;

    const n = await issueNonce(api, w.address);
    assert.match(n.nonce, /^[0-9a-f]{64}$/);
    const s = await verifyAndCreateSession(api, {
      wallet: w.address, nonce: n.nonce, signature: w.sign(n.message),
    });
    assert.equal(s.wallet, w.address);

    const seen = await withAuthenticatedTx(api, s.token, async (tx) => {
      const r = await tx<{ w: string | null }[]>`SELECT current_wallet() AS w`;
      const own = await tx<{ address: string }[]>`
        SELECT address FROM wallets WHERE address = ${w.address}`;
      return { wallet: r[0]!.w, rows: own.length };
    });
    assert.equal(seen.wallet, w.address, 'identity established on the restricted connection');
    assert.equal(seen.rows, 1, 'and the wallet can read its own row');
  });
});
