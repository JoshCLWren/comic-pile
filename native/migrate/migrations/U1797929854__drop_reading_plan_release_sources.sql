-- #7406 contract step (was tracked as #7410): drop the retired Reading Plan
-- release-subscription table after thread-level follows carry every row.
--
-- U1797689922__thread_release_follows.sql created thread_release_follows and
-- copied every list-linked subscription whose list and thread share an owner,
-- deduplicated by (thread_id, external_identity_id), keeping enabled and the
-- newest last_synced_at. Release sync, sync status and cron owner discovery
-- read thread_release_follows through threads.user_id; no runtime code reads
-- reading_plan_release_sources.
--
-- Before dropping, copy any row that reached the legacy table after that
-- migration ran (existing follows win). Rows detached from any owned Reading
-- List never executed and are not copied.
--
-- Forward-only (refinery, append-only): there is no down migration. No reader
-- data is lost because the follow rows already live in thread_release_follows;
-- recovery after a bad deploy is from the pre-migration backup.

INSERT INTO public.thread_release_follows
    (thread_id, external_identity_id, append_list_id, enabled, last_synced_at, created_at, updated_at)
SELECT DISTINCT ON (rps.thread_id, rps.external_identity_id)
       rps.thread_id,
       rps.external_identity_id,
       rps.custom_cbl_list_id,
       rps.enabled,
       rps.last_synced_at,
       rps.created_at,
       rps.updated_at
FROM public.reading_plan_release_sources rps
JOIN public.threads t ON t.id = rps.thread_id
JOIN public.custom_cbl_lists l ON l.id = rps.custom_cbl_list_id AND l.user_id = t.user_id
ORDER BY rps.thread_id, rps.external_identity_id,
         rps.enabled DESC, rps.updated_at DESC NULLS LAST, rps.id
ON CONFLICT (thread_id, external_identity_id) DO NOTHING;

DROP TABLE public.reading_plan_release_sources;
