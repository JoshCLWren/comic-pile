-- Reader-owned Roll include/exclude fact constraints (#7795, scope 1).
-- Readers filter their Roll pool by shared-fact entities (creators,
-- characters, teams and arcs) instead of synthetic `kind:` tags. The choice
-- is stored as rows with real foreign keys, the #7597 shape, mirroring
-- roll_tag_filters/roll_tag_filter_tags:
--   * roll_fact_filters holds one row per reader (include_mode any/all);
--   * roll_fact_filter_entities holds exactly the chosen entities, one row
--     per (reader, entity, mode), FK to the shared entities table.
-- Depends on U1798560895__shared_entities.sql (entities) and
-- U1798568711__shared_facts.sql. Additive only: no backfill, no readers here.

CREATE TABLE public.roll_fact_filters (
    user_id integer NOT NULL REFERENCES public.users(id) ON DELETE CASCADE,
    include_mode text NOT NULL DEFAULT 'any'
        CHECK (include_mode IN ('any', 'all')),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id)
);

CREATE TABLE public.roll_fact_filter_entities (
    user_id integer NOT NULL REFERENCES public.users(id) ON DELETE CASCADE,
    entity_id bigint NOT NULL REFERENCES public.entities(id) ON DELETE CASCADE,
    mode text NOT NULL CHECK (mode IN ('include', 'exclude')),
    PRIMARY KEY (user_id, entity_id, mode)
);
CREATE INDEX roll_fact_filter_entities_entity_id_idx
    ON public.roll_fact_filter_entities (entity_id);
