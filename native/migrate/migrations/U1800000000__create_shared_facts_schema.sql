-- Create schema for shared facts model (#8018).
-- The facts payload is temporary JSON until the structured fact columns from
-- #8265/#8266 land; the guard exemption is owned by the open #8018 design.
CREATE TABLE public.entities (
    id SERIAL PRIMARY KEY,
    name TEXT NOT NULL,
    description TEXT,
    created_at TIMESTAMPTZ DEFAULT NOW(),
    updated_at TIMESTAMPTZ DEFAULT NOW()
);

CREATE TABLE public.entity_source_ids (
    id SERIAL PRIMARY KEY,
    entity_id INT NOT NULL REFERENCES public.entities(id) ON DELETE CASCADE,
    source_id TEXT NOT NULL,
    source_type TEXT NOT NULL CHECK (source_type IN ('comicvine', 'other')),
    UNIQUE (entity_id, source_id)
);

CREATE TABLE public.facts (
    id SERIAL PRIMARY KEY,
    entity_id INT NOT NULL REFERENCES public.entities(id) ON DELETE CASCADE,
    data JSONB NOT NULL,
    created_at TIMESTAMPTZ DEFAULT NOW(),
    updated_at TIMESTAMPTZ DEFAULT NOW()
);

CREATE TABLE public.fact_sources (
    id SERIAL PRIMARY KEY,
    fact_id INT NOT NULL REFERENCES public.facts(id) ON DELETE CASCADE,
    source_id TEXT NOT NULL,
    source_type TEXT NOT NULL CHECK (source_type IN ('comicvine', 'other')),
    UNIQUE (fact_id, source_id)
);

COMMENT ON COLUMN public.facts.data IS 'legacy: #8018';;