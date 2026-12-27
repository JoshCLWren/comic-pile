-- #7900: retire the legacy tag_assignments table after every reader and
-- writer moved to tag_assignments_arc. The arc table is the canonical
-- exclusive-arc assignment store; target_type/target_id disappear with
-- the legacy table.
SET LOCAL lock_timeout = '5s';

ALTER TABLE public.tag_assignments_arc
    ALTER COLUMN id SET DEFAULT nextval('public.tag_assignments_id_seq'::regclass);
ALTER SEQUENCE public.tag_assignments_id_seq OWNED BY public.tag_assignments_arc.id;
SELECT setval(
    'public.tag_assignments_id_seq',
    GREATEST(
        (SELECT COALESCE(MAX(id), 1) FROM public.tag_assignments_arc),
        (SELECT last_value FROM public.tag_assignments_id_seq)
    )
);

DROP TRIGGER IF EXISTS mirror_tag_assignment_arc ON public.tag_assignments;
DROP FUNCTION IF EXISTS public.mirror_tag_assignment_arc();
DROP TABLE public.tag_assignments;

-- The roll pool version triggers were on the legacy table and left with it.
-- The arc table needs its own, or a tag change keeps the cached pool current.
CREATE FUNCTION public.roll_pool_tag_assignment_changed()
RETURNS trigger
LANGUAGE plpgsql
SET search_path = pg_catalog, public
AS $$
DECLARE
    v_tag_id bigint;
    v_thread_id bigint;
    v_issue_id bigint;
    v_custom_cbl_list_id bigint;
    v_pass integer;
BEGIN
    FOR v_pass IN 1..2 LOOP
        IF v_pass = 1 AND TG_OP IN ('UPDATE', 'DELETE') THEN
            v_tag_id := OLD.tag_id;
            v_thread_id := OLD.thread_id;
            v_issue_id := OLD.issue_id;
            v_custom_cbl_list_id := OLD.custom_cbl_list_id;
        ELSIF v_pass = 2 AND TG_OP IN ('INSERT', 'UPDATE') THEN
            v_tag_id := NEW.tag_id;
            v_thread_id := NEW.thread_id;
            v_issue_id := NEW.issue_id;
            v_custom_cbl_list_id := NEW.custom_cbl_list_id;
        ELSE
            CONTINUE;
        END IF;

        -- Bump the tag owner and the owner of the tagged row. A shared tag has no
        -- owner but still changes the filter of the reader who owns the target.
        PERFORM public.bump_roll_pool_version(
            (SELECT g.owner_user_id FROM public.tags g WHERE g.id = v_tag_id), false);
        PERFORM public.bump_roll_pool_version(
            (SELECT t.user_id FROM public.threads t WHERE t.id = v_thread_id), false);
        PERFORM public.bump_roll_pool_version(
            (SELECT t.user_id
             FROM public.issues i
             JOIN public.threads t ON t.id = i.thread_id
             WHERE i.id = v_issue_id),
            false);
        PERFORM public.bump_roll_pool_version(
            (SELECT l.user_id FROM public.custom_cbl_lists l
             WHERE l.id = v_custom_cbl_list_id),
            false);
    END LOOP;
    RETURN NULL;
END
$$;

CREATE TRIGGER tr_tag_assignments_arc_roll_pool_write
AFTER INSERT OR DELETE ON public.tag_assignments_arc
FOR EACH ROW EXECUTE FUNCTION public.roll_pool_tag_assignment_changed();

CREATE TRIGGER tr_tag_assignments_arc_roll_pool_update
AFTER UPDATE ON public.tag_assignments_arc
FOR EACH ROW WHEN (OLD::text IS DISTINCT FROM NEW::text)
EXECUTE FUNCTION public.roll_pool_tag_assignment_changed();
