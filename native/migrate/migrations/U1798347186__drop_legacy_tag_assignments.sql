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
    v_rows public.tag_assignments_arc[] := ARRAY[]::public.tag_assignments_arc[];
    v_row public.tag_assignments_arc;
BEGIN
    IF TG_OP IN ('UPDATE', 'DELETE') THEN
        v_rows := array_append(v_rows, OLD);
    END IF;
    IF TG_OP IN ('INSERT', 'UPDATE') THEN
        v_rows := array_append(v_rows, NEW);
    END IF;

    -- Bump the tag owner and the owner of the tagged row. A shared tag has no
    -- owner but still changes the filter of the reader who owns the target.
    FOREACH v_row IN ARRAY v_rows LOOP
        PERFORM public.bump_roll_pool_version(
            (SELECT g.owner_user_id FROM public.tags g WHERE g.id = v_row.tag_id), false);
        PERFORM public.bump_roll_pool_version(
            (SELECT t.user_id FROM public.threads t WHERE t.id = v_row.thread_id), false);
        PERFORM public.bump_roll_pool_version(
            (SELECT t.user_id
             FROM public.issues i
             JOIN public.threads t ON t.id = i.thread_id
             WHERE i.id = v_row.issue_id),
            false);
        PERFORM public.bump_roll_pool_version(
            (SELECT l.user_id FROM public.custom_cbl_lists l
             WHERE l.id = v_row.custom_cbl_list_id),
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
