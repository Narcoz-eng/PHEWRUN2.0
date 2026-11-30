# Legacy Supabase project — security containment

**Project:** `Phew.run`, ref `nagpbgjmkwgdphuekszw`, eu-west-1, PG 17.6.1.063
**Status: CONTAINMENT NOT APPLIED. Awaiting explicit approval.**
**Exposure is still live.**

Nothing has been deleted, overwritten or modified. The project has **zero**
migrations applied by this engagement (`list_migrations` → `[]`), its three
policies are intact, and its row counts are unchanged (55 / 45 / 874 / 135 /
19 / 12). Every write attempted against it was declined at the tool
permission layer; only reads succeeded.

## 1. Exactly what is exposed

Verified over **public HTTPS with the project's own anon key** — the path a
browser takes — using `Prefer: count=exact` and reading `Content-Range`.

| Table | Rows visible to `anon` | Verdict |
|---|---|---|
| `User` | **`0-0/55`** | **ALL 55 EXPOSED** |
| `Post` | **`0-0/135`** | **ALL 135 EXPOSED** |
| `Comment` | **`0-0/19`** | **ALL 19 EXPOSED** |
| `Account` | `*/0` | denied |
| `Session` | `*/0` | denied |
| `Verification` | `*/0` | denied |
| `TradeFeeEvent` | `*/0` | denied |
| `AccessCode` | `*/0` | denied |
| `Token` | `*/0` | denied |
| `PushSubscription` | `*/0` | denied |

37 of 40 `public` tables have RLS enabled with **zero** policies, which denies
everything. 0 tables have RLS disabled. The exposure is entirely the three
policies in §3.

### Exact columns exposed

**`public."User"` — the serious one.** All 36 columns are readable, including:

| Column | Sensitivity |
|---|---|
| `email` (NOT NULL, all 55 populated) | **direct PII** |
| `walletAddress` (30 populated) | **PII, correlated with email** |
| `tradeFeePayoutAddress` (0 populated) | financial |
| `name`, `username`, `bio`, `image` | profile |
| `isAdmin` (2 true) | **identifies privileged accounts** |
| `role` (`admin`, `user`) | privilege level |
| `invitedById`, `inviteQuota` | social graph |
| `winRate7d/30d`, `avgRoi7d/30d`, `trustScore`, `reputationTier` | trading performance |

Email domains present: `gmail.com`, `hotmail.com`, `outlook.com`, `privy.io`,
`privy.local`, `example.com` — real consumer accounts, Privy wallet-auth
identities, and test rows mixed together.

**`public."Post"`** — `id, content, authorId, createdAt` (135 rows).
**`public."Comment"`** — `id, content, authorId, postId, createdAt, updatedAt, parentId, rootId, depth, kind, replyCount, deletedAt` (19 rows). Note `deletedAt`: soft-deleted comments are still readable.

### Impact

55 emails correlated with 30 wallet addresses is a ready-made phishing target
list for a crypto audience, and `isAdmin = true` names exactly which 2
accounts to target for takeover. The email↔wallet correlation is the part a
password reset cannot undo.

## 2. Role-by-role access

| Role | Read `User`/`Post`/`Comment` | Write any of them | Read the other 37 |
|---|---|---|---|
| `anon` | **YES — verified over HTTPS** | **NO** — no policy grants anon any INSERT/UPDATE/DELETE | NO (`*/0`) |
| `authenticated` | **YES** — covered by the same `TO public` policy | limited: `Post` owner-scoped; `Comment` INSERT currently vacuous (§4); `User` INSERT self-only | NO |
| `service_role` | YES — and bypasses RLS entirely by design | YES | YES |
| `postgres` / owner | YES — bypasses RLS | YES | YES |

`anon`'s inability to write is derived from the authoritative policy list, not
from a probe: in PostgreSQL an operation with **no** permissive policy for the
caller's role is denied, and no policy names `anon` or `public` for any write
command on these tables. A direct write probe was attempted and declined at
the permission layer; it was not retried against production.

## 3. Root cause

Three policies, identical in shape:

| Table | Policy | Permissive | Roles | Cmd | Qual |
|---|---|---|---|---|---|
| `User` | `Enable read access for all users` | PERMISSIVE | `{public}` | SELECT | **`true`** |
| `Post` | `Enable read access for all users` | PERMISSIVE | `{public}` | SELECT | **`true`** |
| `Comment` | `Enable read access for all users` | PERMISSIVE | `{public}` | SELECT | **`true`** |

`{public}` in PostgreSQL means *every* role. `USING (true)` is unconditional.

### The `Comment` finding (item 4 of the brief)

`Comment` looks protected and is not. It carries **both**:

- `Comment_select_owner_or_admin` — `TO authenticated`, `USING (auth.uid()::text = "authorId" OR jwt->>'user_role' = 'admin')` — a correct, properly scoped rule; and
- `Enable read access for all users` — `TO public`, `USING (true)`.

Permissive policies on the same command are **OR-ed**. `USING (true)`
therefore subsumes the stricter policy completely, making it decorative.
Anyone reviewing only the policy *names* would conclude `Comment` was
owner-scoped. It is world-readable.

Dropping the public policy does not remove owner/admin access — it
**activates** it. Verified on the replica (§6).

## 4. A second defect found during this review

`Comment_insert_consolidated` has:

```sql
WITH CHECK (
  (auth.uid()::text = "authorId")
  OR (auth.jwt() ->> 'user_role' = 'admin')
  OR true          -- <-- makes the entire check vacuous
)
```

The trailing `OR true` means any `authenticated` caller may insert a comment
attributed to **any** `authorId` — impersonation.

Not currently exploitable: `auth.users` has **0** rows, so no one can hold an
`authenticated` token. But that is a property of there being no users, not of
the policy. If Supabase Auth is ever enabled on this project it becomes live.
The containment migration fixes it.

## 5. Does anything depend on the public access? (item 5)

Checked, and nothing found — but this is the weakest evidence in the document
and is flagged as such.

| Check | Result |
|---|---|
| Supabase Edge Functions deployed | **none** (`list_edge_functions` → `[]`) |
| `pg_cron` / `http` / `pg_net` extensions | **none** |
| This repository referencing the legacy project | **none** — all 23 browser-reachable files; the only Supabase ref anywhere is the *new* project's ref/URL in `backend/.env.example` |
| Storage buckets / objects | 0 / 0 |

**What I cannot see:** any frontend deployed outside this repository — a
Vercel/Netlify app, a mobile build, or a third party holding the anon key. If
such a consumer exists and reads profiles or the post feed, those views go
empty when the policies drop. For a project being retired that is the correct
trade; if it is still serving users, use the view-based alternative in §7.

## 6. Tested on a disposable copy first (item 7)

The migration was **not** written straight against production. A replica was
built on local PostgreSQL 17.6 reproducing the three tables, the Supabase
roles (`anon`, `authenticated`, `service_role`), stubbed `auth.uid()`/
`auth.jwt()` (returning NULL/`{}`, faithful since the real `auth.users` is
empty), and the **exact** 11-policy set captured from `pg_policies`.

Full cycle, all executed:

| Transition | `anon` sees User/Post/Comment | Exit |
|---|---|---|
| replica built — bug reproduced | **3 / 2 / 1** | 0 |
| containment applied | **0 / 0 / 0** | 0 |
| containment re-applied (idempotency) | 0 / 0 / 0 | 0 |
| containment applied a third time | 0 / 0 / 0 | 0 |
| rollback applied | **3 / 2 / 1 — restored exactly** | 0 |
| containment re-applied | 0 / 0 / 0 | 0 |

Owner-visible data: **3 / 2 / 1 throughout all six transitions.** No row was
ever touched.

Also verified on the replica: after containment, `Comment`'s only SELECT
policy is `Comment_select_owner_or_admin` — the stricter rule became
load-bearing rather than being removed.

**A defect in my own migration was caught this way.** The first version was
not re-runnable: re-applying failed with
`policy "Comment_insert_author_or_admin" for table "Comment" already exists`
(exit 3). Fixed by adding an unconditional `DROP POLICY IF EXISTS` for the new
policy as well. Had this gone straight to production, a retry would have
errored midway.

## 7. The proposed SQL — for approval, not applied

Full file: **`docs/security/legacy-containment.sql`**. It is wrapped in
`BEGIN`/`COMMIT` with an in-transaction verification block that raises (and so
rolls the whole thing back) if any unconditional public SELECT survives.

```sql
BEGIN;

DROP POLICY IF EXISTS "Enable read access for all users" ON public."User";
DROP POLICY IF EXISTS "Enable read access for all users" ON public."Post";
DROP POLICY IF EXISTS "Enable read access for all users" ON public."Comment";

DROP POLICY IF EXISTS "Comment_insert_consolidated"      ON public."Comment";
DROP POLICY IF EXISTS "Comment_insert_author_or_admin"   ON public."Comment";
CREATE POLICY "Comment_insert_author_or_admin" ON public."Comment"
  AS PERMISSIVE FOR INSERT TO authenticated
  WITH CHECK (
    ((SELECT auth.uid())::text = "authorId")
    OR ((SELECT auth.jwt()) ->> 'user_role' = 'admin')
  );

-- plus a DO block that raises if any `TO public ... USING (true)` SELECT
-- policy remains, or if Comment's INSERT check is still vacuous

COMMIT;
```

### Expected effects

| Effect | Detail |
|---|---|
| `anon` and `authenticated` lose unconditional reads | on `User`, `Post`, `Comment` only |
| `Comment` owner/admin SELECT becomes effective | was previously subsumed |
| `Comment` impersonation closed | `OR true` removed |
| Rows, columns, tables, indexes | **unchanged** |
| `service_role` and owner access | **unchanged** (bypass RLS by design) |
| The other 37 tables | **unchanged** (already deny-all) |
| A legacy frontend reading profiles/feed, if one exists | goes empty — see the view alternative in the SQL file |

### Verification steps after approval

```sql
-- 1. must return ZERO rows
SELECT tablename, policyname FROM pg_policies
WHERE schemaname='public' AND cmd='SELECT' AND qual='true'
  AND roles::text LIKE '%public%';

-- 2. Comment's INSERT check must no longer be vacuous
SELECT policyname, with_check FROM pg_policies
WHERE schemaname='public' AND tablename='Comment' AND cmd='INSERT';

-- 3. data intact
SELECT (SELECT count(*) FROM public."User"),
       (SELECT count(*) FROM public."Post"),
       (SELECT count(*) FROM public."Comment");   -- expect 55, 135, 19
```

Then from outside, with the anon key — all three must return `*/0`:

```bash
for t in User Post Comment; do
  curl -sD - -o /dev/null -H "apikey: $ANON" -H "Authorization: Bearer $ANON" \
    -H 'Prefer: count=exact' \
    "https://nagpbgjmkwgdphuekszw.supabase.co/rest/v1/$t?select=id&limit=1" \
    | grep -i content-range
done
```

### Rollback

In the SQL file's rollback section, and **executed** on the replica: it
restored `3 / 2 / 1` exactly. It recreates the three policies as
`AS PERMISSIVE FOR SELECT TO public USING (true)` and restores
`Comment_insert_consolidated` including its `OR true`.

## 8. Disposal obligations (unchanged from the earlier record)

Deleting a Supabase project revokes nothing already issued. In order:

1. **Close the exposure.** The only time-sensitive step; independent of the rest.
2. **Revoke/rotate the 45 `Account` OAuth tokens** at the identity providers.
   `accessToken`, `refreshToken`, `idToken` and `password` live there. These
   are not currently reachable by `anon`, but they exist.
3. **Decide `TradeFeeEvent` retention** (874 rows) on payout-liability grounds
   before any deletion.
4. **One encrypted export**, kept outside this repository, then delete the
   project when retention allows.
5. **Rotate the legacy anon and service-role keys regardless** — the anon key
   has been in public frontend code and appears in this engagement's logs.

## 9. Status summary

| Requirement | Status |
|---|---|
| Identify every affected table and exact columns | **PASSED** |
| Determine which roles can read/write | **PASSED** (writes derived from policy set; direct write probe declined) |
| Verify with actual requests under the relevant roles | **PASSED** — HTTPS as `anon`; SQL as `anon` on the replica |
| Inspect the third exposure (`Comment`) | **PASSED** — 19 rows; stricter policy proven decorative |
| Check for dependent consumers | **PARTIAL** — none found in-repo, no edge functions; external consumers unverifiable |
| Prepare a containment migration | **IMPLEMENTED** — `legacy-containment.sql` |
| Test on a disposable copy first | **PASSED** — 6 transitions on PG 17.6, incl. idempotency and rollback |
| Document rollback and recovery | **PASSED** — written and executed |
| Apply to production | **NOT DONE — awaiting explicit approval** |
