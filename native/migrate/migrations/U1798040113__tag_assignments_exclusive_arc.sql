-- Keep legacy assignments authoritative during the additive stage of #7597.
-- Block writers until the snapshot has been copied and mirroring is installed.
LOCK TABLE public.tag_assignments IN SHARE ROW EXCLUSIVE MODE;

DO $$
DECLARE
    bad_record record;
BEGIN
    SELECT a.id, a.target_type, a.target_id INTO bad_record
    FROM public.tag_assignments a
    LEFT JOIN public.tags t ON t.id = a.tag_id
    LEFT JOIN public.issues i ON a.target_type = 'Issue' AND i.id = a.target_id
    LEFT JOIN public.threads th ON a.target_type = 'Thread' AND th.id = a.target_id
    LEFT JOIN public.custom_cbl_lists l ON a.target_type = 'ReadingList' AND l.id = a.target_id
    WHERE t.id IS NULL OR num_nonnulls(i.id, th.id, l.id) <> 1
    ORDER BY a.id LIMIT 1;
    IF FOUND THEN
        RAISE EXCEPTION 'cannot map tag assignment % (target % %)', bad_record.id,
            bad_record.target_type, bad_record.target_id;
    END IF;
END
$$;

CREATE TABLE public.tag_assignments_arc (
    id integer PRIMARY KEY,
    tag_id integer NOT NULL REFERENCES public.tags(id) ON DELETE CASCADE,
    created_at timestamptz NOT NULL,
    issue_id integer REFERENCES public.issues(id) ON DELETE CASCADE,
    thread_id integer REFERENCES public.threads(id) ON DELETE CASCADE,
    custom_cbl_list_id integer REFERENCES public.custom_cbl_lists(id) ON DELETE CASCADE,
    CHECK (num_nonnulls(issue_id, thread_id, custom_cbl_list_id) = 1)
);

CREATE UNIQUE INDEX tag_assignments_arc_issue_key ON public.tag_assignments_arc (tag_id, issue_id)
    WHERE issue_id IS NOT NULL;
CREATE UNIQUE INDEX tag_assignments_arc_thread_key ON public.tag_assignments_arc (tag_id, thread_id)
    WHERE thread_id IS NOT NULL;
CREATE UNIQUE INDEX tag_assignments_arc_list_key ON public.tag_assignments_arc (tag_id, custom_cbl_list_id)
    WHERE custom_cbl_list_id IS NOT NULL;
CREATE INDEX tag_assignments_arc_tag_idx ON public.tag_assignments_arc (tag_id);
CREATE INDEX tag_assignments_arc_issue_idx ON public.tag_assignments_arc (issue_id);
CREATE INDEX tag_assignments_arc_thread_idx ON public.tag_assignments_arc (thread_id);
CREATE INDEX tag_assignments_arc_list_idx ON public.tag_assignments_arc (custom_cbl_list_id);

INSERT INTO public.tag_assignments_arc (id, tag_id, created_at, issue_id, thread_id, custom_cbl_list_id)
SELECT id, tag_id, created_at,
       CASE target_type WHEN 'Issue' THEN target_id END,
       CASE target_type WHEN 'Thread' THEN target_id END,
       CASE target_type WHEN 'ReadingList' THEN target_id END
FROM public.tag_assignments
ON CONFLICT DO NOTHING;

CREATE FUNCTION public.mirror_tag_assignment_arc() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        DELETE FROM public.tag_assignments_arc WHERE id = OLD.id;
        RETURN NULL;
    END IF;
    IF TG_OP = 'UPDATE' THEN
        IF OLD.id <> NEW.id THEN
            DELETE FROM public.tag_assignments_arc WHERE id = OLD.id;
        END IF;
    END IF;

    -- Historical wire kinds (for example ContinuityPlan, removal only in
    -- the tag routes) have no arc target. They stay legacy-only instead
    -- of failing the legacy write; a row that moves to such a kind drops
    -- its arc row. Canonical kinds still fail atomically when the target
    -- row does not exist, through the arc foreign keys below.
    IF NEW.target_type NOT IN ('Issue', 'Thread', 'ReadingList') THEN
        DELETE FROM public.tag_assignments_arc WHERE id = NEW.id;
        RETURN NULL;
    END IF;

    INSERT INTO public.tag_assignments_arc (id, tag_id, created_at, issue_id, thread_id, custom_cbl_list_id)
    VALUES (NEW.id, NEW.tag_id, NEW.created_at,
            CASE NEW.target_type WHEN 'Issue' THEN NEW.target_id END,
            CASE NEW.target_type WHEN 'Thread' THEN NEW.target_id END,
            CASE NEW.target_type WHEN 'ReadingList' THEN NEW.target_id END)
    ON CONFLICT (id) DO UPDATE SET
        tag_id = EXCLUDED.tag_id,
        created_at = EXCLUDED.created_at,
        issue_id = EXCLUDED.issue_id,
        thread_id = EXCLUDED.thread_id,
        custom_cbl_list_id = EXCLUDED.custom_cbl_list_id;
    RETURN NULL;
END
$$;

CREATE TRIGGER mirror_tag_assignment_arc
AFTER INSERT OR UPDATE OR DELETE ON public.tag_assignments
FOR EACH ROW EXECUTE FUNCTION public.mirror_tag_assignment_arc();
