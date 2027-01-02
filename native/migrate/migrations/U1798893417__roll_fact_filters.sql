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

-- The Roll pool reads both tables, so every change bumps the reader's pool
-- version exactly like roll_tag_filters (U1797829762), or eligible-ids and
-- die-state responses would serve a stale pool.
CREATE TRIGGER tr_roll_fact_filters_roll_pool_write
AFTER INSERT OR DELETE ON public.roll_fact_filters
FOR EACH ROW EXECUTE FUNCTION public.roll_pool_row_changed('user', 'user_id');

CREATE TRIGGER tr_roll_fact_filters_roll_pool_update
AFTER UPDATE ON public.roll_fact_filters
FOR EACH ROW WHEN (OLD::text IS DISTINCT FROM NEW::text)
EXECUTE FUNCTION public.roll_pool_row_changed('user', 'user_id');

CREATE TRIGGER tr_roll_fact_filter_entities_roll_pool_write
AFTER INSERT OR DELETE ON public.roll_fact_filter_entities
FOR EACH ROW EXECUTE FUNCTION public.roll_pool_row_changed('user', 'user_id');

CREATE TRIGGER tr_roll_fact_filter_entities_roll_pool_update
AFTER UPDATE ON public.roll_fact_filter_entities
FOR EACH ROW WHEN (OLD::text IS DISTINCT FROM NEW::text)
EXECUTE FUNCTION public.roll_pool_row_changed('user', 'user_id');
