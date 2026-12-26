-- #7658 step 1: the app stops writing `evidence_json` on the five mapping
-- tables. The typed `mapping_evidence` tables hold that data.
--
-- Four of the five columns already default to '{}'. This gives the fifth the
-- same default, so an insert can leave the column out. The change is metadata
-- only: it rewrites no rows and takes only a brief lock. The copy triggers stay
-- until the drop, so an insert that leaves the column out still gets its typed
-- evidence row.
SET LOCAL lock_timeout = '5s';

ALTER TABLE public.issue_external_identity_mappings
    ALTER COLUMN evidence_json SET DEFAULT '{}'::json;
