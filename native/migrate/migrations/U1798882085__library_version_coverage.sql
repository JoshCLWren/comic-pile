-- #8403: one reader library version for device caches.
--
-- The version is the Roll pool version (#7501): the reader's
-- `roll_pool_versions` row plus `roll_pool_catalog_version`. This adds the
-- tables that library, queue, reading-list, creator and comic-wall reads use
-- and that did not bump it. It adds no second version source.
--
-- Snoozes are the one exception. The Roll pool validator already hashes the
-- active snooze list, and it returns to its old value when a snooze ends, so a
-- snooze must not move the pool version. It moves `snooze_version` in the same
-- row, and the library version adds it.
--
-- A refresh that only re-stamps a timestamp changes nothing a reader sees, so
-- the third column names the stamps that an UPDATE comparison ignores.
DO $$
DECLARE
    v_spec record;
    v_arguments text;
    v_ignored text;
BEGIN
    FOR v_spec IN
        SELECT * FROM (VALUES
            ('queue_exclusion_groups', 'roll_pool', 'user', 'user_id', ''),
            ('custom_cbl_source_links', 'roll_pool', 'user', 'user_id', ''),
            ('reading_abandonment_operations', 'roll_pool', 'user', 'user_id', ''),
            ('dependency_groups', 'roll_pool', 'user', 'user_id', ''),
            ('reading_orders', 'roll_pool', 'user', 'user_id', ''),
            ('roll_tag_filter_tags', 'roll_pool', 'user', 'user_id', ''),
            ('thread_manual_credits', 'roll_pool', 'thread', 'thread_id', ''),
            ('series_publication_status', 'roll_pool', 'thread', 'thread_id', 'checked_at,updated_at'),
            ('reading_order_items', 'roll_pool', 'thread', 'thread_id', ''),
            ('dependency_group_memberships', 'roll_pool', 'thread', 'thread_id', ''),
            ('dependency_group_memberships', 'roll_pool_issue', 'issue', 'issue_id', ''),
            ('issue_metadata_corrections', 'roll_pool', 'issue', 'issue_id', ''),
            ('comicvine_issues', 'roll_pool', 'catalog', '', 'refreshed_at'),
            ('comicvine_volumes', 'roll_pool', 'catalog', '', ''),
            ('comicvine_entities', 'roll_pool', 'catalog', '', ''),
            ('comicvine_issue_entities', 'roll_pool', 'catalog', '', ''),
            ('metron_issue_facts', 'roll_pool', 'catalog', '', 'refreshed_at'),
            ('cbl_source_lists', 'roll_pool', 'catalog', '', 'updated_at')
        ) AS spec(table_name, suffix, mode, columns, ignored)
    LOOP
        v_arguments := quote_literal(v_spec.mode)
            || CASE WHEN v_spec.columns = '' THEN ''
                    ELSE ', ' || quote_literal(v_spec.columns) END;
        v_ignored := CASE WHEN v_spec.ignored = '' THEN 'OLD::text IS DISTINCT FROM NEW::text'
                          ELSE format(
                              '(to_jsonb(OLD) - %1$L::text[]) IS DISTINCT FROM (to_jsonb(NEW) - %1$L::text[])',
                              '{' || v_spec.ignored || '}')
                     END;
        EXECUTE format(
            'CREATE TRIGGER tr_%s_%s_write
             AFTER INSERT OR DELETE ON public.%I
             FOR EACH ROW EXECUTE FUNCTION public.roll_pool_row_changed(%s)',
            v_spec.table_name, v_spec.suffix, v_spec.table_name, v_arguments
        );
        EXECUTE format(
            'CREATE TRIGGER tr_%s_%s_update
             AFTER UPDATE ON public.%I
             FOR EACH ROW WHEN (%s)
             EXECUTE FUNCTION public.roll_pool_row_changed(%s)',
            v_spec.table_name, v_spec.suffix, v_spec.table_name, v_ignored, v_arguments
        );
    END LOOP;
END;
$$;

ALTER TABLE public.roll_pool_versions
    ADD COLUMN snooze_version bigint NOT NULL DEFAULT 0 CHECK (snooze_version >= 0);

CREATE FUNCTION public.bump_reader_snooze_version()
RETURNS trigger
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = pg_catalog, public
AS $$
DECLARE
    v_user integer;
BEGIN
    IF TG_OP = 'DELETE' THEN
        v_user := OLD.user_id;
    ELSE
        v_user := NEW.user_id;
    END IF;
    -- A cascade from a deleted reader finds no user row and bumps nothing.
    INSERT INTO public.roll_pool_versions AS v (user_id, snooze_version)
    SELECT v_user, 1
    WHERE EXISTS (SELECT 1 FROM public.users WHERE id = v_user)
    ON CONFLICT (user_id) DO UPDATE SET snooze_version = v.snooze_version + 1;
    RETURN NULL;
END;
$$;

CREATE TRIGGER tr_thread_snoozes_library_version_write
AFTER INSERT OR DELETE ON public.thread_snoozes
FOR EACH ROW EXECUTE FUNCTION public.bump_reader_snooze_version();

CREATE TRIGGER tr_thread_snoozes_library_version_update
AFTER UPDATE ON public.thread_snoozes
FOR EACH ROW WHEN (OLD::text IS DISTINCT FROM NEW::text)
EXECUTE FUNCTION public.bump_reader_snooze_version();
