-- #7501: a cheap version for each reader's Roll pool.
--
-- `GET /api/v2/roll/eligible-issue-ids` answers 304 from this version without
-- running the eligibility query. Triggers bump the version, so every writer of
-- a table the pool reads is covered, including writers added later.
--
-- `roll_pool_versions` holds one row for each reader. `roll_pool_catalog_version`
-- holds one row for catalog tables that every reader shares. A reader's pool
-- version is the sum of the two. Both only grow, so the sum changes on every bump.

CREATE TABLE public.roll_pool_versions (
    user_id integer PRIMARY KEY REFERENCES public.users(id) ON DELETE CASCADE,
    version bigint NOT NULL DEFAULT 0 CHECK (version >= 0)
);

CREATE TABLE public.roll_pool_catalog_version (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    version bigint NOT NULL DEFAULT 0 CHECK (version >= 0)
);

INSERT INTO public.roll_pool_catalog_version (singleton, version) VALUES (true, 0);

-- Bump one reader's version (or the catalog version when p_user_id is NULL and
-- p_catalog is true) at most once in each transaction. A transaction-local
-- setting records what this transaction already bumped, so a bulk write does
-- one upsert for each reader. Readers only see committed state, so one bump in
-- each transaction is enough.
--
-- SECURITY DEFINER so an application role never needs write privileges on the
-- version tables.
CREATE FUNCTION public.bump_roll_pool_version(p_user_id integer, p_catalog boolean)
RETURNS void
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = pg_catalog, public
AS $$
DECLARE
    v_key text;
    v_seen text := coalesce(current_setting('comicpile.roll_pool_bumped', true), '');
BEGIN
    IF p_catalog THEN
        v_key := ',catalog,';
    ELSIF p_user_id IS NULL THEN
        RETURN;
    ELSE
        v_key := ',' || p_user_id::text || ',';
    END IF;
    IF position(v_key IN v_seen) > 0 THEN
        RETURN;
    END IF;

    IF p_catalog THEN
        INSERT INTO public.roll_pool_catalog_version AS c (singleton, version)
        VALUES (true, 1)
        ON CONFLICT (singleton) DO UPDATE SET version = c.version + 1;
    ELSE
        -- A cascade from a deleted reader finds no user row and bumps nothing.
        INSERT INTO public.roll_pool_versions AS v (user_id, version)
        SELECT p_user_id, 1
        WHERE EXISTS (SELECT 1 FROM public.users WHERE id = p_user_id)
        ON CONFLICT (user_id) DO UPDATE SET version = v.version + 1;
    END IF;

    PERFORM set_config(
        'comicpile.roll_pool_bumped',
        CASE WHEN v_seen = '' THEN v_key ELSE v_seen || substr(v_key, 2) END,
        true
    );
END;
$$;

-- Resolve the reader that owns one row and bump that reader.
--
-- TG_ARGV[0] names how the owner is found:
--   user    : the row's own column TG_ARGV[1] is the reader id
--   thread  : column TG_ARGV[1] is a thread id
--   issue   : columns TG_ARGV[1..] are issue ids
--   list    : column TG_ARGV[1] is a custom reading list id
--   tag     : a tag row. Its owner is bumped. A shared (global) tag can sit
--             in any reader's filter, so it bumps the catalog version.
--   assignment : a tag assignment. Both the tag owner and the owner of the
--                tagged thread, issue or reading list are bumped, because a
--                shared tag has no owner but still changes a reader's filter.
--   catalog : the row is shared by every reader
CREATE FUNCTION public.roll_pool_row_changed()
RETURNS trigger
LANGUAGE plpgsql
SET search_path = pg_catalog, public
AS $$
DECLARE
    v_mode text := TG_ARGV[0];
    v_rows jsonb[] := ARRAY[]::jsonb[];
    v_row jsonb;
    v_index integer;
    v_value text;
    v_owner integer;
BEGIN
    IF v_mode = 'catalog' THEN
        PERFORM public.bump_roll_pool_version(NULL, true);
        RETURN NULL;
    END IF;

    IF TG_OP IN ('UPDATE', 'DELETE') THEN
        v_rows := v_rows || to_jsonb(OLD);
    END IF;
    IF TG_OP IN ('INSERT', 'UPDATE') THEN
        v_rows := v_rows || to_jsonb(NEW);
    END IF;

    IF v_mode = 'tag' THEN
        FOREACH v_row IN ARRAY v_rows LOOP
            PERFORM public.bump_roll_pool_version((v_row ->> 'owner_user_id')::integer, false);
            IF v_row ->> 'scope' = 'global' THEN
                PERFORM public.bump_roll_pool_version(NULL, true);
            END IF;
        END LOOP;
        RETURN NULL;
    END IF;

    IF v_mode = 'assignment' THEN
        FOREACH v_row IN ARRAY v_rows LOOP
            PERFORM public.bump_roll_pool_version(
                (SELECT g.owner_user_id FROM public.tags g
                 WHERE g.id = (v_row ->> 'tag_id')::integer),
                false);
            v_value := v_row ->> 'target_id';
            CONTINUE WHEN v_value IS NULL;
            v_owner := CASE lower(v_row ->> 'target_type')
                WHEN 'thread' THEN
                    (SELECT t.user_id FROM public.threads t WHERE t.id = v_value::integer)
                WHEN 'issue' THEN
                    (SELECT t.user_id
                     FROM public.issues i
                     JOIN public.threads t ON t.id = i.thread_id
                     WHERE i.id = v_value::integer)
                WHEN 'readinglist' THEN
                    (SELECT l.user_id FROM public.custom_cbl_lists l WHERE l.id = v_value::integer)
            END;
            PERFORM public.bump_roll_pool_version(v_owner, false);
        END LOOP;
        RETURN NULL;
    END IF;

    FOREACH v_row IN ARRAY v_rows LOOP
        FOR v_index IN 1 .. TG_NARGS - 1 LOOP
            v_value := v_row ->> TG_ARGV[v_index];
            CONTINUE WHEN v_value IS NULL;
            v_owner := CASE v_mode
                WHEN 'user' THEN v_value::integer
                WHEN 'thread' THEN
                    (SELECT t.user_id FROM public.threads t WHERE t.id = v_value::integer)
                WHEN 'issue' THEN
                    (SELECT t.user_id
                     FROM public.issues i
                     JOIN public.threads t ON t.id = i.thread_id
                     WHERE i.id = v_value::integer)
                WHEN 'list' THEN
                    (SELECT l.user_id FROM public.custom_cbl_lists l WHERE l.id = v_value::integer)
            END;
            PERFORM public.bump_roll_pool_version(v_owner, false);
        END LOOP;
    END LOOP;
    RETURN NULL;
END;
$$;

-- One INSERT/DELETE trigger and one UPDATE trigger for each table the pool
-- reads. An UPDATE that changes nothing bumps nothing. The row text compares
-- rows with json columns, which have no equality operator.
DO $$
DECLARE
    v_spec record;
BEGIN
    FOR v_spec IN
        SELECT * FROM (VALUES
            ('threads', 'user', 'user_id'),
            ('custom_cbl_lists', 'user', 'user_id'),
            ('custom_cbl_overlap_decisions', 'user', 'user_id'),
            ('collection_exclusions', 'user', 'user_id'),
            ('roll_tag_filters', 'user', 'user_id'),
            ('global_cbl_definition_adoptions', 'user', 'user_id'),
            ('user_preferences', 'user', 'user_id'),
            ('tags', 'tag', ''),
            ('issues', 'thread', 'thread_id'),
            ('thread_external_series_mappings', 'thread', 'thread_id'),
            ('issue_external_identity_mappings', 'issue', 'issue_id'),
            ('dependencies', 'issue', 'source_issue_id, target_issue_id'),
            ('custom_cbl_entries', 'list', 'list_id'),
            ('tag_assignments', 'assignment', ''),
            ('external_identities', 'catalog', ''),
            ('catalog_series', 'catalog', ''),
            ('catalog_issues', 'catalog', ''),
            ('global_cbl_definitions', 'catalog', '')
        ) AS spec(table_name, mode, columns)
    LOOP
        EXECUTE format(
            'CREATE TRIGGER tr_%1$s_roll_pool_write
             AFTER INSERT OR DELETE ON public.%1$I
             FOR EACH ROW EXECUTE FUNCTION public.roll_pool_row_changed(%2$L%3$s)',
            v_spec.table_name,
            v_spec.mode,
            CASE WHEN v_spec.columns = '' THEN ''
                 ELSE ', ' || (SELECT string_agg(quote_literal(btrim(c)), ', ')
                               FROM unnest(string_to_array(v_spec.columns, ',')) AS c)
            END
        );
        EXECUTE format(
            'CREATE TRIGGER tr_%1$s_roll_pool_update
             AFTER UPDATE ON public.%1$I
             FOR EACH ROW WHEN (OLD::text IS DISTINCT FROM NEW::text)
             EXECUTE FUNCTION public.roll_pool_row_changed(%2$L%3$s)',
            v_spec.table_name,
            v_spec.mode,
            CASE WHEN v_spec.columns = '' THEN ''
                 ELSE ', ' || (SELECT string_agg(quote_literal(btrim(c)), ', ')
                               FROM unnest(string_to_array(v_spec.columns, ',')) AS c)
            END
        );
    END LOOP;
END;
$$;

-- Events: only the types the die state reads. A roll event does not change the
-- pool, so it skips the trigger function completely.
CREATE TRIGGER tr_events_roll_pool_insert
AFTER INSERT ON public.events
FOR EACH ROW
WHEN (NEW.type IN ('rate', 'snooze', 'undo', 'unsnooze', 'manual_die', 'reset_dice'))
EXECUTE FUNCTION public.roll_pool_row_changed('user', 'user_id');

CREATE TRIGGER tr_events_roll_pool_delete
AFTER DELETE ON public.events
FOR EACH ROW
WHEN (OLD.type IN ('rate', 'snooze', 'undo', 'unsnooze', 'manual_die', 'reset_dice'))
EXECUTE FUNCTION public.roll_pool_row_changed('user', 'user_id');

CREATE TRIGGER tr_events_roll_pool_update
AFTER UPDATE ON public.events
FOR EACH ROW
WHEN (OLD::text IS DISTINCT FROM NEW::text
      AND (OLD.type IN ('rate', 'snooze', 'undo', 'unsnooze', 'manual_die', 'reset_dice')
           OR NEW.type IN ('rate', 'snooze', 'undo', 'unsnooze', 'manual_die', 'reset_dice')))
EXECUTE FUNCTION public.roll_pool_row_changed('user', 'user_id');
