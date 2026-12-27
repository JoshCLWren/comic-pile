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
