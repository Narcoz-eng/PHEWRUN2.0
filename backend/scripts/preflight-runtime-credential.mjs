#!/usr/bin/env node
/**
 * Deployment preflight: is DATABASE_URL an isolated runtime credential?
 *
 * This closes the half of O-3 that no migration can reach. `0006` creates
 * `phew_api_login` and proves it is contained; it cannot prove that the
 * deployed service actually *uses* it. A service that holds the owner password
 * makes every policy in 0004, every guarantee in 0005 and every assertion in
 * 0006 decorative, because the owner bypasses RLS on its own tables and
 * `RESET ROLE` hands it back whenever a handler asks.
 *
 * So this runs as the service, with the service's connection string, and
 * refuses to let the deploy proceed unless the credential is the restricted
 * one. It is the only check here that connects as the thing being shipped
 * rather than as a role that can inspect it.
 *
 *   node scripts/preflight-runtime-credential.mjs
 *
 * Exit 0 = the credential is contained. Exit 1 = do not deploy.
 *
 * ## What this deliberately does NOT do
 *
 * It does not fix anything, create roles or grant privileges. A preflight that
 * repairs what it finds is a preflight that will one day grant a privilege in
 * production because a check failed. It reports and exits.
 *
 * ## Why most assertions are negative
 *
 * Every check below except the first two is of the form "this must be denied".
 * Asserting that the catalog *says* a role is harmless tells you what the
 * catalog says; attempting the escape and being refused tells you what
 * actually happens. Only the second is evidence, and the difference is exactly
 * what made 0006 necessary after 0004 had already "passed".
 */

import postgres from 'postgres';

const URL = process.env.DATABASE_URL;
const EXPECTED_ROLE = process.env.PHEW_RUNTIME_ROLE ?? 'phew_api_login';
const PRIVILEGE_ROLE = process.env.PHEW_PRIVILEGE_ROLE ?? 'phew_api';

if (!URL) {
  console.error('FAIL: DATABASE_URL is not set. Nothing to check.');
  process.exit(1);
}

const sql = postgres(URL, { max: 1, onnotice: () => {}, connect_timeout: 15 });

let failures = 0;
let checks = 0;
/** Every result, in order, for the machine-readable summary at the end. */
const results = [];

/**
 * Report one check.
 *
 * IDs are STABLE and explicit rather than positional, so a failure can be
 * referenced in a report, a runbook or a CI annotation and still mean the same
 * check after the file is reordered. `RO` marks a check that only reads;
 * `RB` marks one that attempts a mutation inside a transaction that is always
 * rolled back. Nothing here mutates.
 */
function record(id, ok, label, { expected = '', observed = '', mode = 'RO' } = {}) {
  checks++;
  if (!ok) failures++;
  results.push({ id, ok, label, expected, observed, mode });
  const tag = ok ? 'PASS' : 'FAIL';
  const line = `  ${tag}  ${id}  ${label}  [${mode}]`;
  const detail = ok
    ? (observed ? `
          observed: ${observed}` : '')
    : `
          expected: ${expected || '(see description)'}` +
      `
          observed: ${observed || '(none)'}`;
  (ok ? console.log : console.error)(line + detail);
}

function pass(id, label, observed = '', mode = 'RO') {
  record(id, true, label, { observed, mode });
}

function fail(id, label, observed, expected = '', mode = 'RO') {
  record(id, false, label, { expected, observed, mode });
}

/** Sentinel used to force a rollback after a probe that was not refused. */
const ROLLBACK = Symbol('preflight-rollback');

/**
 * Assert that a statement is refused, and refused for the right reason.
 *
 * Every probe runs inside a transaction that is ALWAYS rolled back, including
 * when the statement succeeds. This matters more than it looks: the probes are
 * `CREATE TABLE`, `CREATE SCHEMA`, `DELETE FROM drizzle.__drizzle_migrations`
 * and `ALTER TABLE ... DISABLE ROW LEVEL SECURITY`. Run against a credential
 * that is NOT contained — which is the entire point of this script — they all
 * succeed, and the first version of this helper therefore left a stray table
 * behind and emptied the migration journal of the database it was auditing.
 *
 * A preflight that damages what it inspects is worse than no preflight.
 */
async function mustDeny(id, label, stmt, match) {
  try {
    await sql.begin(async (tx) => {
      await stmt(tx);
      // Not refused. Unwind the transaction so the statement's effect does not
      // survive this check, and report it after the rollback.
      throw ROLLBACK;
    });
  } catch (e) {
    if (e === ROLLBACK) {
      fail(id, label, 'the statement SUCCEEDED (rolled back, no damage)',
           `refused matching ${match}`, 'RB');
      return;
    }
    const msg = String(e.message);
    if (match.test(msg)) {
      pass(id, label, msg.split('\n')[0].slice(0, 90), 'RB');
    } else {
      fail(id, label, msg.split('\n')[0], `refused matching ${match}`, 'RB');
    }
    return;
  }
  fail(id, label, 'probe did not report an outcome', 'a definite allow or deny', 'RB');
}

async function main() {
  console.log(`\nRuntime credential preflight against ${redact(URL)}`);
  console.log(`Expecting to authenticate as "${EXPECTED_ROLE}" with privileges via "${PRIVILEGE_ROLE}".\n`);

  // ── 1. who are we, actually ──────────────────────────────────────────────
  const [who] = await sql`
    SELECT current_user::text AS cur, session_user::text AS sess,
           current_database()::text AS db, version() AS v`;

  if (who.sess === EXPECTED_ROLE) {
    pass('ID-01', 'authenticates as the runtime login role', `session_user=${who.sess}`);
  } else {
    fail(
      'ID-01',
      'authenticates as the runtime login role',
      `session_user=${who.sess}`,
      `session_user=${EXPECTED_ROLE}; an owner or superuser credential bypasses the whole model`,
    );
  }

  // ── 2. role attributes ───────────────────────────────────────────────────
  const [attrs] = await sql`
    SELECT rolsuper, rolbypassrls, rolcreaterole, rolcreatedb, rolreplication,
           rolinherit, rolcanlogin
      FROM pg_roles WHERE rolname = session_user`;

  for (const [id, flag, label] of [
    ['AT-01', 'rolsuper', 'is not a SUPERUSER'],
    ['AT-02', 'rolbypassrls', 'does not have BYPASSRLS'],
    ['AT-03', 'rolcreaterole', 'does not have CREATEROLE'],
    ['AT-04', 'rolcreatedb', 'does not have CREATEDB'],
    ['AT-05', 'rolreplication', 'does not have REPLICATION'],
  ]) {
    if (attrs?.[flag] === false) pass(id, label, `${flag}=false`);
    else fail(id, label, `${flag}=${attrs?.[flag]}`, `${flag}=false`);
  }

  // ── 3. the escape surface: what can SET ROLE reach? ─────────────────────
  const memberships = await sql`
    SELECT g.rolname::text AS role
      FROM pg_auth_members m
      JOIN pg_roles g ON g.oid = m.roleid
      JOIN pg_roles u ON u.oid = m.member
     WHERE u.rolname = session_user`;
  const names = memberships.map((r) => r.role).sort();

  if (names.length === 1 && names[0] === PRIVILEGE_ROLE) {
    pass('ESC-01', 'is a member of exactly one role', `memberships=[${PRIVILEGE_ROLE}]`);
  } else {
    fail(
      'ESC-01',
      'is a member of exactly one role',
      `memberships=[${names.join(', ')}] — SET ROLE can reach every one`,
      `memberships=[${PRIVILEGE_ROLE}]`,
    );
  }

  // A membership chain is transitive, so the privilege role's own memberships
  // widen the surface just as much.
  const indirect = await sql`
    SELECT g.rolname::text AS role
      FROM pg_auth_members m
      JOIN pg_roles g ON g.oid = m.roleid
      JOIN pg_roles u ON u.oid = m.member
     WHERE u.rolname = ${PRIVILEGE_ROLE}`;
  if (indirect.length === 0) pass('ESC-02', `${PRIVILEGE_ROLE} is a member of nothing`, 'memberships=[]');
  else fail('ESC-02', `${PRIVILEGE_ROLE} is a member of nothing`,
            `memberships=[${indirect.map((r) => r.role).join(', ')}]`, 'memberships=[]');

  // ── 4. RESET ROLE must not be an escalation ─────────────────────────────
  await sql.begin(async (tx) => {
    await tx`SET LOCAL ROLE ${tx(PRIVILEGE_ROLE)}`;
    await tx`RESET ROLE`;
    const [back] = await tx`SELECT current_user::text AS cur`;
    if (back.cur === EXPECTED_ROLE) {
      pass('ESC-03', 'RESET ROLE returns to the runtime role, not to an owner',
           `current_user=${back.cur}`, 'RB');
    } else {
      fail('ESC-03', 'RESET ROLE returns to the runtime role, not to an owner',
           `current_user=${back.cur}`, `current_user=${EXPECTED_ROLE}`, 'RB');
    }
  });

  // ── 5. it must own nothing: an owner bypasses RLS on its own tables ─────
  const owned = await sql`
    SELECT c.relname::text AS name
      FROM pg_class c
      JOIN pg_namespace n ON n.oid = c.relnamespace
      JOIN pg_roles o ON o.oid = c.relowner
     WHERE n.nspname = 'public' AND o.rolname IN (session_user, ${PRIVILEGE_ROLE})`;
  if (owned.length === 0) pass('OWN-01', 'owns no relation in public', 'owned=0');
  else fail('OWN-01', 'owns no relation in public',
            `owned=${owned.length}: ${owned.map((r) => r.name).slice(0, 8).join(', ')}…`,
            'owned=0 (an owner bypasses RLS on its own tables)');

  // ── 6. no DDL: the service must not hold migration rights ───────────────
  await mustDeny(
    'DDL-01',
    'cannot CREATE TABLE (holds no migration rights)',
    (tx) => tx`CREATE TABLE preflight_should_fail (x int)`,
    /permission denied/i,
  );
  await mustDeny(
    'DDL-02',
    'cannot create a shadowing schema',
    (tx) => tx`CREATE SCHEMA preflight_should_fail`,
    /permission denied/i,
  );
  await mustDeny(
    'DDL-03',
    'cannot write to the migration journal',
    (tx) => tx`DELETE FROM drizzle.__drizzle_migrations`,
    /permission denied|does not exist/i,
  );

  // ── 7. it must not be able to forge an identity ─────────────────────────
  await mustDeny(
    'IDN-01',
    'cannot call set_config, so app.wallet is not forgeable',
    (tx) => tx`SELECT set_config('app.wallet', 'attacker', true)`,
    /permission denied/i,
  );

  // ── 8. RLS must be on, and not disableable from here ────────────────────
  const noRls = await sql`
    SELECT c.relname::text AS name
      FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
     WHERE n.nspname = 'public' AND c.relkind = 'r' AND NOT c.relrowsecurity`;
  if (noRls.length === 0) pass('RLS-01', 'every table in public has RLS enabled', 'withoutRls=0');
  else fail('RLS-01', 'every table in public has RLS enabled',
            `withoutRls=${noRls.map((r) => r.name).join(', ')}`, 'withoutRls=0');

  await mustDeny(
    'RLS-02',
    'cannot disable RLS on a table it can read',
    (tx) => tx`ALTER TABLE positions DISABLE ROW LEVEL SECURITY`,
    /must be owner|permission denied/i,
  );

  // ── 9. SECURITY DEFINER audit ───────────────────────────────────────────
  // Every SECDEF function runs as its owner, so each is a potential
  // escalation path. Three properties, checked from here rather than trusted.
  const secdef = await sql`
    SELECT p.proname::text AS name,
           o.rolname::text AS owner,
           p.proconfig,
           has_function_privilege('public', p.oid, 'EXECUTE') AS public_exec
      FROM pg_proc p
      JOIN pg_namespace n ON n.oid = p.pronamespace
      JOIN pg_roles o ON o.oid = p.proowner
     WHERE n.nspname = 'public' AND p.prosecdef`;

  if (secdef.length === 0) {
    fail('SDF-00', 'SECURITY DEFINER functions were found to audit',
         'count=0 — is 0005 applied?', 'count>0');
  } else {
    const unpinned = secdef.filter(
      (f) => !(f.proconfig ?? []).some((c) => c.startsWith('search_path=')),
    );
    const publicExec = secdef.filter((f) => f.public_exec);
    const ownedByRuntime = secdef.filter(
      (f) => f.owner === EXPECTED_ROLE || f.owner === PRIVILEGE_ROLE,
    );

    if (unpinned.length === 0)
      pass('SDF-01', 'every SECURITY DEFINER function pins search_path',
           `audited=${secdef.length}, unpinned=0`);
    else
      fail('SDF-01', 'every SECURITY DEFINER function pins search_path',
           `unpinned=${unpinned.map((f) => f.name).join(', ')}`, 'unpinned=0');

    if (publicExec.length === 0)
      pass('SDF-02', 'no SECURITY DEFINER function is EXECUTEable by PUBLIC', 'publicExecutable=0');
    else
      fail('SDF-02', 'no SECURITY DEFINER function is EXECUTEable by PUBLIC',
           `publicExecutable=${publicExec.map((f) => f.name).join(', ')}`, 'publicExecutable=0');

    // A SECDEF function owned by the runtime role would run as the runtime
    // role, which defeats the point in the other direction: it would be a
    // privilege-escalation path INTO whatever the runtime role can do, from
    // anything that can call it.
    if (ownedByRuntime.length === 0)
      pass('SDF-03', 'no SECURITY DEFINER function is owned by a runtime role', 'ownedByRuntime=0');
    else
      fail('SDF-03', 'no SECURITY DEFINER function is owned by a runtime role',
           `ownedByRuntime=${ownedByRuntime.map((f) => f.name).join(', ')}`, 'ownedByRuntime=0');
  }

  // ── 10. the privileged tables must stay out of reach ────────────────────
  for (const table of ['fee_ledger', 'reconciliation_runs', 'audit_log']) {
    await mustDeny(
      `PRV-${['fee_ledger','reconciliation_runs','audit_log'].indexOf(table) + 1}`,
      `cannot read ${table}`,
      (tx) => tx`SELECT 1 FROM ${sql(table)} LIMIT 1`,
      /permission denied/i,
    );
  }

  // ── 11. identity is write-once within a transaction ─────────────────────
  // The hole that was found in this project's own code: a compromised handler
  // that could call set_config twice could promote itself to any wallet.
  // Check 7 covers the mechanism; this covers the replacement.
  // Deliberately NOT routed through mustDeny: that helper opens its own
  // transaction, which would discard both the `SET LOCAL ROLE` and the first
  // begin_session call that this check depends on. The rollback at the end is
  // what keeps the probe from leaving a session behind.
  try {
    await sql.begin(async (tx) => {
      await tx`SET LOCAL ROLE ${tx(PRIVILEGE_ROLE)}`;
      try {
        await tx`SELECT begin_session('11111111111111111111111111111112')`;
      } catch (e) {
        const msg = String(e.message);
        if (/permission denied/i.test(msg)) {
          fail('IDN-02', 'begin_session is reachable by the runtime role',
               msg.split('\n')[0], 'callable by the privilege role', 'RB');
        } else {
          // Refusing an unknown wallet is correct behaviour, not a failure: it
          // shows the function is reachable AND validates its input.
          pass('IDN-02', 'begin_session is reachable and validates its input',
               msg.split('\n')[0].slice(0, 70), 'RB');
        }
        throw ROLLBACK;
      }
      // The identity is established. A second call must be refused — this is
      // the control that replaced the set_config hole.
      try {
        await tx`SELECT begin_session('2222222222222222222222222222222X')`;
        fail('IDN-03', 'the established identity cannot be changed mid-transaction',
             'a second begin_session SUCCEEDED (rolled back)',
             'the second call is refused', 'RB');
      } catch (e) {
        if (e === ROLLBACK) throw e;
        const msg = String(e.message);
        if (/already|permission denied/i.test(msg)) {
          pass('IDN-03', 'the established identity cannot be changed mid-transaction',
               msg.split('\n')[0].slice(0, 70), 'RB');
        } else {
          fail('IDN-03', 'the established identity cannot be changed mid-transaction',
               msg.split('\n')[0], 'refused with already/permission denied', 'RB');
        }
      }
      throw ROLLBACK;
    });
  } catch (e) {
    // A failed probe must not abort the whole preflight: the remaining checks
    // are still worth reporting, and an aborted run reads as "inconclusive"
    // when the answer was in fact available.
    if (e !== ROLLBACK) {
      fail('IDN-04', 'the identity checks completed',
           String(e.message).split('\n')[0], 'the block ran to completion');
    }
  }

  // One block per failure, IDs first, so a CI annotation or a runbook can name
  // the exact check without needing the raw log.
  const failed = results.filter((r) => !r.ok);
  if (failed.length) {
    console.error('\nFAILED CHECKS');
    for (const r of failed) {
      console.error(`  ${r.id}  ${r.label}`);
      console.error(`        expected: ${r.expected}`);
      console.error(`        observed: ${r.observed}`);
    }
    console.error(`\nFAILED IDS: ${failed.map((r) => r.id).join(',')}`);
  }

  console.log(`\n${checks} checks, ${failures} failure${failures === 1 ? '' : 's'}.`);
  console.log(`Role:     expected ${EXPECTED_ROLE}; authenticated as ${who.sess}`);
  console.log(`Database: ${who.db}`);
  console.log(`Server:   ${String(who.v).split(',')[0]}`);

  if (failures > 0) {
    console.error(
      '\nDO NOT DEPLOY. The credential this service would use is not contained.\n' +
        'See docs/security/deployment-database-security.md.',
    );
    process.exit(1);
  }
  console.log('\nRuntime credential is contained. Safe to deploy on this check alone.');
}

/**
 * Hide the password before printing. Done with a regex rather than the WHATWG
 * `URL` class: `postgres:` is not a "special scheme", so assigning to
 * `url.password` is a no-op there and the result is either unchanged or
 * unparseable — which is what the first version printed.
 *
 * The role name is kept deliberately. It is the single most useful thing in
 * this output and it is not a secret; the whole check is about which role it is.
 */
function redact(u) {
  return String(u).replace(/^([^:]+:\/\/[^:/@]+):[^@]*@/, '$1:***@');
}

try {
  await main();
} catch (e) {
  // A connection failure or an unexpected error is a FAILED preflight, never a
  // skipped one. A check that cannot run has not passed.
  console.error(`\nFAIL: the preflight could not complete: ${e.message}`);
  console.error('DO NOT DEPLOY. A check that cannot run has not passed.');
  process.exitCode = 1;
} finally {
  await sql.end({ timeout: 5 });
}
