-- CHECK constraint on tags.scope (#7913, part of #7603).
--
-- scope is the tag visibility vocabulary the API writes: 'global' tags are
-- shared with every reader (admin-created, owner_user_id NULL) and 'private'
-- tags belong to exactly one reader. The evidence for these two values and
-- no others:
--
--   * create_tag (native/roll-service/src/tags.rs) matches the request scope
--     against "global" and "private" and rejects anything else with 400;
--   * the TagScope wire enum (native/roll-service/src/tags/types.rs) lists
--     Global and Private, and its contract test pins the documented enum to
--     ["global", "private"];
--   * the partial unique indexes uq_tags_global_names / uq_tags_private_names
--     (V1__baseline.sql) partition the table on exactly scope = 'global' and
--     scope = 'private';
--   * every tag fixture in the codebase inserts only these two values.
--
-- The issue body proposed ('adopter_participation', 'global'); that value is
-- not written to tags anywhere in the codebase (it is a CBL snapshot JSON
-- field in global_cbl/participation.rs) and could not fit the varchar(10)
-- column anyway. Per the #7603 rule the CHECK is built from the values the
-- code writes, so the constraint enumerates ('global', 'private').
--
-- After this migration an INSERT or UPDATE with any other scope fails with a
-- check-constraint error instead of silently storing a row no visibility
-- rule can read. scope is NOT NULL, so no NULL branch is needed.

ALTER TABLE public.tags
    ADD CONSTRAINT ck_tags_scope
    CHECK (scope IN ('global', 'private'));