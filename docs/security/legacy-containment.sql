-- ============================================================================
-- CONTAINMENT MIGRATION for the legacy Supabase project `Phew.run`
--   project ref: nagpbgjmkwgdphuekszw
--
-- STATUS: NOT APPLIED. Presented for explicit approval.
--
-- Purpose: stop `anon` (and therefore the whole internet, since the anon key
-- ships in any frontend) from reading 55 real email addresses, 30 linked
-- wallet addresses, and the identities of 2 admin accounts.
--
-- Destroys no data. Drops no table, column or row. Only removes three
-- PERMISSIVE SELECT policies whose qualifier is the literal `true` and whose
-- role is `public`.
--
-- Rollback is in the companion section at the bottom.
-- Tested on a disposable local replica first: see legacy-project-containment.md
-- ============================================================================

BEGIN;

-- ── 1. The actual exposure ─────────────────────────────────────────────────
--
-- All three are `AS PERMISSIVE FOR SELECT TO public USING (true)`. The role
-- `public` in PostgreSQL means every role, so this grants anon, authenticated
-- and service_role alike.
--
-- Note on Comment: it ALSO has `Comment_select_owner_or_admin`, which is
-- correctly scoped to the author or an admin. That stricter policy is
-- currently decorative, because permissive policies on the same command are
-- OR-ed together and `USING (true)` subsumes it. Dropping the public policy
-- does not remove owner/admin access — it activates it.

DROP POLICY IF EXISTS "Enable read access for all users" ON public."User";
DROP POLICY IF EXISTS "Enable read access for all users" ON public."Post";
DROP POLICY IF EXISTS "Enable read access for all users" ON public."Comment";

-- ── 2. Close the impersonation hole on Comment ─────────────────────────────
--
-- `Comment_insert_consolidated` has WITH CHECK:
--     (auth.uid()::text = "authorId") OR (jwt->>'user_role' = 'admin') OR true
--
-- The trailing `OR true` makes the entire check vacuous: any authenticated
-- caller may insert a comment attributed to ANY authorId. It is not currently
-- exploitable because auth.users is empty, so nobody can hold an
-- `authenticated` token — but that is a property of there being no users, not
-- of the policy. If Supabase Auth is ever enabled on this project it becomes
-- live impersonation.
--
-- Replaced with the same rule minus the `OR true`.

-- Both drops are unconditional so the migration is re-runnable. Without the
-- second one a re-apply fails with `policy ... already exists` (exit 3), which
-- was caught on the disposable replica.
DROP POLICY IF EXISTS "Comment_insert_consolidated" ON public."Comment";
DROP POLICY IF EXISTS "Comment_insert_author_or_admin" ON public."Comment";
CREATE POLICY "Comment_insert_author_or_admin" ON public."Comment"
  AS PERMISSIVE FOR INSERT TO authenticated
  WITH CHECK (
    ((SELECT auth.uid())::text = "authorId")
    OR ((SELECT auth.jwt()) ->> 'user_role' = 'admin')
  );

-- ── 3. Verify, inside the same transaction ─────────────────────────────────
--
-- If any unconditional public SELECT policy survives, this raises and the
-- whole migration rolls back rather than reporting partial success.

DO $verify$
DECLARE
  leftover text;
BEGIN
  SELECT string_agg(tablename || '.' || policyname, ', ')
    INTO leftover
  FROM pg_policies
  WHERE schemaname = 'public'
    AND cmd = 'SELECT'
    AND qual = 'true'
    AND roles::text LIKE '%public%';

  IF leftover IS NOT NULL THEN
    RAISE EXCEPTION
      'containment incomplete: unconditional public SELECT still present on %',
      leftover;
  END IF;

  IF EXISTS (
    SELECT 1 FROM pg_policies
    WHERE schemaname='public' AND tablename='Comment'
      AND cmd='INSERT' AND with_check LIKE '%OR true%'
  ) THEN
    RAISE EXCEPTION 'containment incomplete: Comment INSERT check still vacuous';
  END IF;

  RAISE NOTICE 'containment verified: no unconditional public SELECT remains';
END
$verify$;

COMMIT;

-- ============================================================================
-- ROLLBACK — restores the previous state exactly as captured on 2026-11-29
-- ============================================================================
-- BEGIN;
--
-- CREATE POLICY "Enable read access for all users" ON public."User"
--   AS PERMISSIVE FOR SELECT TO public USING (true);
-- CREATE POLICY "Enable read access for all users" ON public."Post"
--   AS PERMISSIVE FOR SELECT TO public USING (true);
-- CREATE POLICY "Enable read access for all users" ON public."Comment"
--   AS PERMISSIVE FOR SELECT TO public USING (true);
--
-- DROP POLICY IF EXISTS "Comment_insert_author_or_admin" ON public."Comment";
-- CREATE POLICY "Comment_insert_consolidated" ON public."Comment"
--   AS PERMISSIVE FOR INSERT TO authenticated
--   WITH CHECK (
--     ((SELECT auth.uid())::text = "authorId")
--     OR (auth.jwt() ->> 'user_role' = 'admin')
--     OR true
--   );
--
-- COMMIT;
-- ============================================================================

-- ============================================================================
-- ALTERNATIVE, if a legacy frontend is still live and needs public profiles
-- ============================================================================
-- Do NOT restore `USING (true)` on "User". Expose only non-sensitive columns
-- through a view, which leaves email, walletAddress and tradeFeePayoutAddress
-- unreachable:
--
-- CREATE VIEW public.user_public
--   WITH (security_invoker = false) AS
--   SELECT id, name, username, image, bio, level, xp, "isVerified",
--          "reputationTier", "createdAt"
--   FROM public."User"
--   WHERE COALESCE("isBanned", false) = false;
--
-- GRANT SELECT ON public.user_public TO anon, authenticated;
--
-- Note: `security_invoker = false` makes the view run as its owner and so
-- bypass the base table's RLS deliberately — that is the point, but it means
-- the column list above IS the security boundary. Adding a column to that
-- SELECT publishes it to the internet.
-- ============================================================================
