-- #7894: keep the existing arrays as the rollback copy. The runner executes
-- this migration transactionally; block writes between validation and cut-in.
LOCK TABLE public.roll_tag_filters IN SHARE ROW EXCLUSIVE MODE;

DO $$
BEGIN
    IF EXISTS (
        SELECT 1 FROM public.roll_tag_filters f
        CROSS JOIN LATERAL unnest(f.include_tag_ids || f.exclude_tag_ids) ids(tag_id)
        WHERE NOT EXISTS (SELECT 1 FROM public.tags t WHERE t.id = ids.tag_id)
    ) THEN
        RAISE EXCEPTION 'roll_tag_filters contains a missing or unmappable tag id';
    END IF;
END
$$;

CREATE TABLE public.roll_tag_filter_tags (
    user_id integer NOT NULL REFERENCES public.users(id) ON DELETE CASCADE,
    tag_id integer NOT NULL REFERENCES public.tags(id) ON DELETE CASCADE,
    mode text NOT NULL CHECK (mode IN ('include', 'exclude')),
    PRIMARY KEY (user_id, tag_id, mode)
);
CREATE INDEX roll_tag_filter_tags_tag_id_idx ON public.roll_tag_filter_tags(tag_id);

INSERT INTO public.roll_tag_filter_tags (user_id, tag_id, mode)
SELECT f.user_id, unnest(f.include_tag_ids), 'include' FROM public.roll_tag_filters f
UNION ALL
SELECT f.user_id, unnest(f.exclude_tag_ids), 'exclude' FROM public.roll_tag_filters f
ON CONFLICT DO NOTHING;

CREATE FUNCTION public.sync_roll_tag_filter_tags() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP <> 'INSERT' THEN
        DELETE FROM public.roll_tag_filter_tags WHERE user_id = OLD.user_id;
    END IF;
    IF TG_OP <> 'DELETE' THEN
        INSERT INTO public.roll_tag_filter_tags (user_id, tag_id, mode)
        SELECT NEW.user_id, unnest(NEW.include_tag_ids), 'include'
        UNION ALL
        SELECT NEW.user_id, unnest(NEW.exclude_tag_ids), 'exclude'
        ON CONFLICT DO NOTHING;
    END IF;
    RETURN NULL;
END
$$;

CREATE TRIGGER sync_roll_tag_filter_tags
AFTER INSERT OR UPDATE OR DELETE ON public.roll_tag_filters
FOR EACH ROW EXECUTE FUNCTION public.sync_roll_tag_filter_tags();
