# Legacy Supabase project — inventory and disposition

**Project:** `Phew.run` — ref `nagpbgjmkwgdphuekszw`, eu-west-1
**Created:** 2026-01-23 · **Status:** ACTIVE_HEALTHY · **Postgres:** 17.6.1.063
**Action taken on it:** read-only inventory only. **Nothing deleted, nothing
overwritten, project left running and available**, per instruction.

> ## ⚠ OPEN SECURITY ISSUE — ACTION REQUIRED
>
> This project is **publicly exposing 55 real people's email addresses and 30
> linked wallet addresses** to anyone holding its anon key. The anon key is
> public by design in any frontend. Remediation was authorised but **both
> attempts to apply it were declined at the tool-permission layer, so the
> exposure is still open.** The exact SQL is in §4; it needs to be run from the
> Supabase SQL editor.

## 1. Correcting the earlier count

An earlier status report in this engagement described "55 user accounts" based
on the Supabase table listing. That listing reports `rows` from
`pg_class.reltuples`, which is a **planner estimate** and reads `0` for tables
that have never been `ANALYZE`d.

It was wrong here in both directions:

| Relation | `reltuples` estimate | **Exact `count(*)`** |
|---|---|---|
| `auth.users` | 0 | **0** (genuinely empty) |
| `public.User` | 0 | **55** |
| `public.TradeFeeEvent` | 0 | **874** |
| `public.Post` | 0 | **135** |
| `public.Token` | 0 | **122** |
| `public.Account` | 0 | **45** |
| `public._prisma_migrations` | 0 | **15** |
| `public.AccessCode` | 0 | **12** |

Had the estimate been trusted, the conclusion would have been that the project
was empty and safe to discard — destroying 55 accounts and 874 financial
records. Every count in this document is an exact `count(*)`.

The 55 accounts are real. They live in `public.User`, **not** `auth.users`:
authentication is application-managed (Better Auth — the
`User`/`Account`/`Session`/`Verification` quartet), not Supabase Auth. That
matters, because it means Supabase's own auth protections do not apply and RLS
is the only database-layer control.

## 2. What the data is

A Prisma-managed social / token-trading application — an entirely different
product from Phew Run. 40 tables in `public`.

**Sensitive, in order of severity:**

| Table | Rows | Sensitive contents |
|---|---|---|
| `Account` | 45 | `accessToken`, `refreshToken`, `idToken`, `password` — live OAuth credentials and password hashes |
| `User` | 55 | `email` (NOT NULL — all 55 populated), `name`, `username`, `bio`, `walletAddress` (30), `isAdmin` (2), `role` |
| `Verification` | 0 | `value` — verification tokens |
| `PushSubscription` | 0 | `p256dh`, `auth` — web-push crypto keys |
| `TradeFeeEvent` | 874 | financial fee-attribution events |
| `AccessCode` | 12 | invite codes, `maxUses`, `isRevoked` |

Email domains present: `gmail.com`, `hotmail.com`, `outlook.com`,
`privy.io`, `privy.local`, `example.com`. So the set is a mix of real consumer
accounts, Privy-generated wallet-auth identities, and test rows — **not** a
purely synthetic dataset.

No storage objects (`storage.objects` = 0, `storage.buckets` = 0).

## 3. The exposure, as verified

Probed over public HTTPS with the project's own anon key — the exact path a
browser takes. Row counts read from PostgREST's `Content-Range` header with
`Prefer: count=exact`.

| Table | Visible to `anon` | Verdict |
|---|---|---|
| `User` | **`0-0/55`** | **ALL 55 ROWS EXPOSED** |
| `Post` | **`0-0/135`** | **ALL 135 ROWS EXPOSED** |
| `Account` | `*/0` | denied ✓ |
| `Verification` | `*/0` | denied ✓ |
| `Session` | `*/0` | denied ✓ |
| `TradeFeeEvent` | `*/0` | denied ✓ |
| `AccessCode` | `*/0` | denied ✓ |
| `PushSubscription` | `*/0` | denied ✓ |
| `Token` | `*/0` | denied ✓ |

Field-level confirmation on `User` (values deliberately **not** recorded here;
only counts and one redacted sample were ever retrieved):

```
rows returned to anon        : 55
rows carrying a real email   : 55
sample (fully redacted)      : <local-part>@<consumer-mail-provider>
rows with walletAddress      : 30
rows with payout address     : 0
admin accounts identifiable  : 2
roles exposed                : ['admin', 'user']
```

**Cause.** Three tables carry a policy named `Enable read access for all users`:

| Table | permissive | roles | cmd | qual |
|---|---|---|---|---|
| `User` | PERMISSIVE | `{public}` | SELECT | **`true`** |
| `Post` | PERMISSIVE | `{public}` | SELECT | **`true`** |
| `Comment` | PERMISSIVE | `{public}` | SELECT | **`true`** |

`roles = {public}` includes both `anon` and `authenticated`; `qual = true` is
unconditional. The credential tables are safe only because they have **zero**
policies, and RLS-enabled-with-no-policies denies everything.

**Impact.** 55 email addresses correlated with 30 wallet addresses is a
ready-made phishing target list, and the 2 rows with `isAdmin = true` identify
exactly who to target for account takeover. The wallet↔email correlation is
the part that cannot be undone by a password reset.

## 4. Remediation — AUTHORISED BUT NOT APPLIED

The chosen remediation was: drop the permissive read policies. It destroys no
data, removes no table, keeps the project running, and is reversible.

Two attempts were made and **both were declined at the tool-permission layer**
(`execute_sql` → declined; `apply_migration` → declined). No third attempt was
made. **Run this yourself in the Supabase SQL editor:**

```sql
-- Closes the anon PII exposure. Drops no data and no table.
DROP POLICY IF EXISTS "Enable read access for all users" ON public."User";
DROP POLICY IF EXISTS "Enable read access for all users" ON public."Post";

-- Third instance, found after the decision was taken. public."Comment" also
-- retains Comment_select_owner_or_admin, so owner/admin reads still work.
DROP POLICY IF EXISTS "Enable read access for all users" ON public."Comment";
```

Verify afterwards — this should return **zero rows**:

```sql
SELECT tablename, policyname FROM pg_policies
WHERE schemaname = 'public' AND cmd = 'SELECT' AND qual = 'true';
```

**To reverse**, exactly as they were:

```sql
CREATE POLICY "Enable read access for all users" ON public."User"
  AS PERMISSIVE FOR SELECT TO public USING (true);
CREATE POLICY "Enable read access for all users" ON public."Post"
  AS PERMISSIVE FOR SELECT TO public USING (true);
CREATE POLICY "Enable read access for all users" ON public."Comment"
  AS PERMISSIVE FOR SELECT TO public USING (true);
```

**Expected side effect:** if the legacy frontend is still deployed and reads
profiles or the post feed with the anon key, those views will go empty. For a
project being retired that is the correct trade; if it is still in use, the
replacement is a policy scoped to non-sensitive columns via a view, not a
return to `USING (true)`.

## 5. Migration, preservation, disposal

**Migration into Phew Run: none required.** The schemas share no concepts. The
legacy product is a social feed with trader metrics; Phew Run is a
liquidity-lock protocol whose authority is on-chain state. The only
superficially common fields are `User.walletAddress`, `xp` and `level`, and
Phew Run derives all three from chain data keyed by wallet, so importing them
would mean seeding a cache with unverifiable numbers. `wallets.address` in the
new schema is populated by the indexer, not by import.

The one thing worth extracting, if anything, is the 30 `walletAddress` values
as a contact/allow list for an announcement — a product decision, not a
technical dependency.

**Preservation:** keep. 874 `TradeFeeEvent` rows are financial records of
fees attributed to real users; if any payout obligation was ever represented
there, discarding it destroys the evidence. Retain until that is positively
ruled out.

**Secure disposal — the real obligation.** This project holds personal data
(emails) belonging to 55 identifiable people, plus live OAuth tokens and
password hashes for 45. Once the product is confirmed retired:

1. Close the exposure (§4). **Do this first and independently of everything
   else** — it is the only time-sensitive step.
2. Revoke/rotate the 45 `Account` OAuth tokens at the identity providers.
   Dropping the database does not invalidate a token already issued.
3. Decide retention for `TradeFeeEvent` on the basis of payout liability.
4. Take one encrypted export for the retention period, then delete the
   project. Keep the export out of this repository.
5. Rotate the legacy anon and service-role keys regardless, since the anon key
   has been in public frontend code and both appear in this engagement's logs.

Steps 2 and 5 are the ones most often skipped: deleting a Supabase project
revokes nothing that was already handed out.

## 6. Evidence classification

| Claim | Level |
|---|---|
| Project exists, ACTIVE_HEALTHY, PG 17.6.1.063 | **Executed** — `list_projects` |
| Exact row counts (55 / 874 / 135 / 122 / 45 / 12) | **Executed** — `count(*)` |
| Column structure and sensitivity | **Executed** — `information_schema.columns` |
| Three `qual = true` SELECT policies on `{public}` | **Executed** — `pg_policies` |
| 55 `User` rows readable by anon over HTTPS | **Executed** — PostgREST `Content-Range: 0-0/55` |
| 55 emails + 30 wallets + 2 admins in that response | **Executed** — parsed, redacted |
| Credential tables denied to anon | **Executed** — `*/0` on 7 tables |
| Remediation applied | **NOT DONE** — declined twice; exposure open |
| Nothing was deleted or overwritten | **Executed** — all writes declined; only reads succeeded |
