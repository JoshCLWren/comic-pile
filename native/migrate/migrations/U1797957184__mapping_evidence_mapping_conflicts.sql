-- #7643 Mapping evidence 3/4: move
-- `global_comicvine_mapping_conflicts.evidence_json` into typed
-- `mapping_evidence` tables and a typed one-to-one conflict-facts table.
--
-- Additive only (owner rule 2026-12-20): this file creates a new table,
-- indexes, functions and a trigger, and copies data. It drops no object or
-- column, changes no pre-existing column and deletes no row. It does not
-- UPDATE any existing row of `global_comicvine_mapping_conflicts` (R10); the
-- five conflict facts live in `mapping_conflict_facts`, keyed one-to-one by
-- `conflict_id`. The backfill fills that new table with INSERT ... ON
-- CONFLICT DO NOTHING. The old `evidence_json` column stays complete and is
-- still written, so rolling the app back is safe. The drop step is #7658.
--
-- Shape: one `mapping_evidence` row per conflict (`mapping_conflict_id` set,
-- the exclusive-arc column and unique partial index from #7641). The five
-- conflict facts are stripped from the evidence document and stored in
-- `mapping_conflict_facts`:
--   * `edition_key`: the competing personal mapping's edition key. In V15 it
--     equals `global_comicvine_mapping_conflicts.edition_key`, but in the V16
--     repair rows the conflict row holds the winner's key and the JSON holds
--     the losing key, so it is stored as `competing_edition_key`.
--   * `external_id`: `competing_external_id` (provider external id).
--   * `status`: `competing_status`, CHECKed to the mapping status values.
--   * `user_id`: FK `users(id)`.
--   * `personal_mapping_id`: polymorphic by `mapping_kind` -> exclusive arc
--     `personal_issue_mapping_id` FK `issue_external_identity_mappings(id)` or
--     `personal_series_mapping_id` FK `thread_external_series_mappings(id)`,
--     with a CHECK that at most one is set and it matches `mapping_kind`.
-- Every new FK has a leading index (ADR R3). The FKs use ON DELETE SET NULL so
-- a conflict fact snapshot survives deletion of the personal mapping or user.
-- The original id is not lost: the trigger on the facts table moves it into
-- `mapping_evidence_repairs` as `dangling` before #7658 drops the JSON, so the
-- read path still returns it.
--
-- Remaining evidence keys go through #7641/#7642's `mapping_evidence_write`,
-- and reads rebuild the document through
-- `global_comicvine_mapping_conflict_evidence_json(id)`. A value that does not
-- fit (unknown key, wrong type, non-enumerated status, missing FK parent) is
-- kept verbatim in `mapping_evidence_repairs` and returned unchanged by the
-- read path. The backfill is strict: any `unparsed` value stops the migration
-- with a report by key; dangling ids are counted and kept as repairs.

CREATE TABLE public.mapping_conflict_facts (
    conflict_id INTEGER PRIMARY KEY
        REFERENCES public.global_comicvine_mapping_conflicts (id) ON DELETE CASCADE,
    mapping_kind TEXT NOT NULL,
    user_id INTEGER REFERENCES public.users (id) ON DELETE SET NULL,
    personal_issue_mapping_id INTEGER
        REFERENCES public.issue_external_identity_mappings (id) ON DELETE SET NULL,
    personal_series_mapping_id INTEGER
        REFERENCES public.thread_external_series_mappings (id) ON DELETE SET NULL,
    competing_status TEXT,
    competing_external_id TEXT,
    competing_edition_key TEXT,
    CONSTRAINT ck_mapping_conflict_facts_kind CHECK (
        mapping_kind IN ('issue', 'series')
    ),
    CONSTRAINT ck_mapping_conflict_facts_competing_status CHECK (
        competing_status IS NULL OR competing_status IN (
            'unresolved', 'candidate', 'confirmed', 'rejected', 'deferred'
        )
    ),
    CONSTRAINT ck_mapping_conflict_facts_personal_mapping CHECK (
        num_nonnulls(personal_issue_mapping_id, personal_series_mapping_id) <= 1
        AND (mapping_kind = 'issue' OR personal_issue_mapping_id IS NULL)
        AND (mapping_kind = 'series' OR personal_series_mapping_id IS NULL)
    )
);

COMMENT ON COLUMN public.mapping_conflict_facts.competing_external_id
    IS 'external-id';

CREATE INDEX IF NOT EXISTS ix_mapping_conflict_facts_user
    ON public.mapping_conflict_facts (user_id);
CREATE INDEX IF NOT EXISTS ix_mapping_conflict_facts_personal_issue_mapping
    ON public.mapping_conflict_facts (personal_issue_mapping_id);
CREATE INDEX IF NOT EXISTS ix_mapping_conflict_facts_personal_series_mapping
    ON public.mapping_conflict_facts (personal_series_mapping_id);

-- A fact row is a snapshot. When ON DELETE SET NULL clears one of its FKs, the
-- original id goes to `mapping_evidence_repairs` as `dangling` (the tag the
-- copy already uses for an id whose row is gone), so
-- `mapping_evidence_as_json` keeps returning it after #7658 drops the JSON.
-- A sync that clears a fact because the document no longer has the key leaves
-- the target row in place, so the NOT EXISTS guard keeps this to real deletes.
CREATE FUNCTION public.mapping_conflict_facts_keep_deleted_id() RETURNS TRIGGER
LANGUAGE plpgsql AS $$
DECLARE
    evidence BIGINT;
BEGIN
    SELECT e.id INTO evidence
    FROM public.mapping_evidence e
    WHERE e.mapping_conflict_id = NEW.conflict_id;
    IF evidence IS NULL THEN
        RETURN NULL;
    END IF;
    IF OLD.user_id IS NOT NULL AND NEW.user_id IS NULL
       AND NOT EXISTS (SELECT 1 FROM public.users u WHERE u.id = OLD.user_id) THEN
        INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
        VALUES (evidence, 'dangling', 'user_id', OLD.user_id::TEXT)
        ON CONFLICT (evidence_id, repair_tag, field) DO NOTHING;
    END IF;
    IF OLD.personal_issue_mapping_id IS NOT NULL AND NEW.personal_issue_mapping_id IS NULL
       AND NOT EXISTS (
           SELECT 1 FROM public.issue_external_identity_mappings m
           WHERE m.id = OLD.personal_issue_mapping_id
       ) THEN
        INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
        VALUES (evidence, 'dangling', 'personal_mapping_id', OLD.personal_issue_mapping_id::TEXT)
        ON CONFLICT (evidence_id, repair_tag, field) DO NOTHING;
    END IF;
    IF OLD.personal_series_mapping_id IS NOT NULL AND NEW.personal_series_mapping_id IS NULL
       AND NOT EXISTS (
           SELECT 1 FROM public.thread_external_series_mappings m
           WHERE m.id = OLD.personal_series_mapping_id
       ) THEN
        INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
        VALUES (evidence, 'dangling', 'personal_mapping_id', OLD.personal_series_mapping_id::TEXT)
        ON CONFLICT (evidence_id, repair_tag, field) DO NOTHING;
    END IF;
    RETURN NULL;
END
$$;

CREATE TRIGGER tr_mapping_conflict_facts_keep_deleted_id
    AFTER UPDATE ON public.mapping_conflict_facts
    FOR EACH ROW EXECUTE FUNCTION public.mapping_conflict_facts_keep_deleted_id();

-- Copies one conflict's evidence into `mapping_evidence` and its five conflict
-- facts into `mapping_conflict_facts`. Idempotent: the upsert keeps one
-- evidence row per conflict and `mapping_evidence_write` replaces derived rows.
-- The backfill inserts fresh rows (ON CONFLICT DO NOTHING would also be safe
-- for a new table); the trigger uses the same upsert to keep facts in step.
-- Returns how many values went to `unparsed` (evidence + conflict facts).
CREATE FUNCTION public.mapping_evidence_sync_mapping_conflict(
    p_conflict_id INTEGER,
    p_doc JSONB
) RETURNS INTEGER
LANGUAGE plpgsql AS $$
DECLARE
    doc JSONB := CASE WHEN jsonb_typeof(p_doc) = 'object' THEN p_doc ELSE '{}'::JSONB END;
    evidence_doc JSONB;
    evidence BIGINT;
    unparsed INTEGER := 0;
    parsed TEXT;
    v_kind TEXT;
    v_user_id INTEGER;
    v_issue_mapping_id INTEGER;
    v_series_mapping_id INTEGER;
    v_status TEXT;
    v_external_id TEXT;
    v_edition_key TEXT;
BEGIN
    IF jsonb_typeof(p_doc) = 'object' THEN
        evidence_doc := p_doc - 'edition_key' - 'personal_mapping_id'
            - 'user_id' - 'external_id' - 'status';
    ELSE
        evidence_doc := p_doc;
    END IF;

    SELECT c.mapping_kind INTO v_kind
    FROM public.global_comicvine_mapping_conflicts c
    WHERE c.id = p_conflict_id;

    INSERT INTO public.mapping_evidence (mapping_conflict_id)
    VALUES (p_conflict_id)
    ON CONFLICT (mapping_conflict_id) WHERE mapping_conflict_id IS NOT NULL
    DO UPDATE SET updated_at = NOW()
    RETURNING id INTO evidence;
    unparsed := public.mapping_evidence_write(evidence, evidence_doc);

    IF jsonb_typeof(p_doc) = 'object' THEN
        IF doc -> 'edition_key' IS NOT NULL THEN
            IF jsonb_typeof(doc -> 'edition_key') = 'null' THEN
                INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
                VALUES (evidence, 'null', 'edition_key', 'null');
            ELSE
                parsed := public.mapping_evidence_parse('text', doc -> 'edition_key');
                IF parsed IS NULL THEN
                    INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
                    VALUES (evidence, 'unparsed', 'edition_key', (doc -> 'edition_key')::TEXT);
                    unparsed := unparsed + 1;
                ELSE
                    v_edition_key := parsed;
                END IF;
            END IF;
        END IF;

        IF doc -> 'external_id' IS NOT NULL THEN
            IF jsonb_typeof(doc -> 'external_id') = 'null' THEN
                INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
                VALUES (evidence, 'null', 'external_id', 'null');
            ELSE
                parsed := public.mapping_evidence_parse('text', doc -> 'external_id');
                IF parsed IS NULL THEN
                    INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
                    VALUES (evidence, 'unparsed', 'external_id', (doc -> 'external_id')::TEXT);
                    unparsed := unparsed + 1;
                ELSE
                    v_external_id := parsed;
                END IF;
            END IF;
        END IF;

        IF doc -> 'status' IS NOT NULL THEN
            IF jsonb_typeof(doc -> 'status') = 'null' THEN
                INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
                VALUES (evidence, 'null', 'status', 'null');
            ELSE
                parsed := public.mapping_evidence_parse('text', doc -> 'status');
                IF parsed IS NULL OR parsed NOT IN (
                    'unresolved', 'candidate', 'confirmed', 'rejected', 'deferred'
                ) THEN
                    INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
                    VALUES (evidence, 'unparsed', 'status', (doc -> 'status')::TEXT);
                    unparsed := unparsed + 1;
                ELSE
                    v_status := parsed;
                END IF;
            END IF;
        END IF;

        IF doc -> 'user_id' IS NOT NULL THEN
            IF jsonb_typeof(doc -> 'user_id') = 'null' THEN
                INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
                VALUES (evidence, 'null', 'user_id', 'null');
            ELSE
                parsed := public.mapping_evidence_parse('int', doc -> 'user_id');
                IF parsed IS NULL THEN
                    INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
                    VALUES (evidence, 'unparsed', 'user_id', (doc -> 'user_id')::TEXT);
                    unparsed := unparsed + 1;
                ELSIF NOT EXISTS (
                    SELECT 1 FROM public.users u WHERE u.id = parsed::INTEGER
                ) THEN
                    INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
                    VALUES (evidence, 'dangling', 'user_id', (doc -> 'user_id')::TEXT);
                ELSE
                    v_user_id := parsed::INTEGER;
                END IF;
            END IF;
        END IF;

        IF doc -> 'personal_mapping_id' IS NOT NULL THEN
            IF jsonb_typeof(doc -> 'personal_mapping_id') = 'null' THEN
                INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
                VALUES (evidence, 'null', 'personal_mapping_id', 'null');
            ELSE
                parsed := public.mapping_evidence_parse('int', doc -> 'personal_mapping_id');
                IF parsed IS NULL THEN
                    INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
                    VALUES (evidence, 'unparsed', 'personal_mapping_id',
                            (doc -> 'personal_mapping_id')::TEXT);
                    unparsed := unparsed + 1;
                ELSIF v_kind = 'issue' THEN
                    IF EXISTS (
                        SELECT 1 FROM public.issue_external_identity_mappings m
                        WHERE m.id = parsed::INTEGER
                    ) THEN
                        v_issue_mapping_id := parsed::INTEGER;
                    ELSE
                        INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
                        VALUES (evidence, 'dangling', 'personal_mapping_id',
                                (doc -> 'personal_mapping_id')::TEXT);
                    END IF;
                ELSIF v_kind = 'series' THEN
                    IF EXISTS (
                        SELECT 1 FROM public.thread_external_series_mappings m
                        WHERE m.id = parsed::INTEGER
                    ) THEN
                        v_series_mapping_id := parsed::INTEGER;
                    ELSE
                        INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
                        VALUES (evidence, 'dangling', 'personal_mapping_id',
                                (doc -> 'personal_mapping_id')::TEXT);
                    END IF;
                ELSE
                    INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
                    VALUES (evidence, 'dangling', 'personal_mapping_id',
                            (doc -> 'personal_mapping_id')::TEXT);
                END IF;
            END IF;
        END IF;
    END IF;

    INSERT INTO public.mapping_conflict_facts (
        conflict_id,
        mapping_kind,
        user_id,
        personal_issue_mapping_id,
        personal_series_mapping_id,
        competing_status,
        competing_external_id,
        competing_edition_key
    ) VALUES (
        p_conflict_id,
        v_kind,
        v_user_id,
        v_issue_mapping_id,
        v_series_mapping_id,
        v_status,
        v_external_id,
        v_edition_key
    )
    ON CONFLICT (conflict_id) DO UPDATE SET
        mapping_kind = EXCLUDED.mapping_kind,
        user_id = EXCLUDED.user_id,
        personal_issue_mapping_id = EXCLUDED.personal_issue_mapping_id,
        personal_series_mapping_id = EXCLUDED.personal_series_mapping_id,
        competing_status = EXCLUDED.competing_status,
        competing_external_id = EXCLUDED.competing_external_id,
        competing_edition_key = EXCLUDED.competing_edition_key;

    RETURN unparsed;
END
$$;

CREATE FUNCTION public.mapping_evidence_mapping_conflict_trigger() RETURNS TRIGGER
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM public.mapping_evidence_sync_mapping_conflict(NEW.id, NEW.evidence_json);
    RETURN NULL;
END
$$;

CREATE TRIGGER tr_global_comicvine_mapping_conflicts_evidence
    AFTER INSERT OR UPDATE OF evidence_json ON public.global_comicvine_mapping_conflicts
    FOR EACH ROW EXECUTE FUNCTION public.mapping_evidence_mapping_conflict_trigger();

-- The read path: rebuilds the original evidence document from the typed
-- conflict-facts row and the `mapping_evidence` row. Repairs (`null`,
-- `unparsed`, `dangling`, `method`, repair notes) come back unchanged through
-- `mapping_evidence_as_json`; typed conflict facts win when present.
CREATE FUNCTION public.global_comicvine_mapping_conflict_evidence_json(
    p_conflict_id INTEGER
) RETURNS JSONB
LANGUAGE plpgsql STABLE AS $$
BEGIN
    RETURN (
    WITH conflict AS (
        SELECT COALESCE((
            SELECT jsonb_strip_nulls(jsonb_build_object(
                'user_id', f.user_id,
                'personal_mapping_id',
                    COALESCE(f.personal_issue_mapping_id, f.personal_series_mapping_id),
                'status', f.competing_status,
                'external_id', f.competing_external_id,
                'edition_key', f.competing_edition_key
            ))
            FROM public.mapping_conflict_facts f
            WHERE f.conflict_id = c.id
        ), '{}'::JSONB) AS doc
        FROM public.global_comicvine_mapping_conflicts c
        WHERE c.id = p_conflict_id
    ),
    evidence AS (
        SELECT COALESCE(
            (SELECT public.mapping_evidence_as_json(e.id)
             FROM public.mapping_evidence e
             WHERE e.mapping_conflict_id = p_conflict_id),
            '{}'::JSONB
        ) AS doc
    )
    SELECT conflict.doc || evidence.doc
    FROM conflict CROSS JOIN evidence
    );
END
$$;

-- Backfill. Strict: any value that does not fit stops the migration with a
-- report by key, and the migration transaction copies nothing.
DO $$
DECLARE
    unparsed_total INTEGER;
    report TEXT;
    copied INTEGER;
    dangling INTEGER;
    repair_notes INTEGER;
BEGIN
    PERFORM public.mapping_evidence_sync_mapping_conflict(c.id, c.evidence_json::JSONB)
    FROM public.global_comicvine_mapping_conflicts c;

    SELECT COALESCE(sum(n), 0), string_agg(field || '=' || n, ', ' ORDER BY field)
    INTO unparsed_total, report
    FROM (
        SELECT r.field, count(*) AS n
        FROM public.mapping_evidence_repairs r
        JOIN public.mapping_evidence e ON e.id = r.evidence_id
        WHERE e.mapping_conflict_id IS NOT NULL AND r.repair_tag = 'unparsed'
        GROUP BY r.field
    ) by_key;
    IF unparsed_total > 0 THEN
        RAISE EXCEPTION 'public.mapping_evidence mapping conflict backfill: values that do not fit, by key: %', report;
    END IF;

    SELECT count(*) INTO copied
    FROM public.mapping_evidence WHERE mapping_conflict_id IS NOT NULL;
    SELECT count(*) INTO dangling
    FROM public.mapping_evidence_repairs r
    JOIN public.mapping_evidence e ON e.id = r.evidence_id
    WHERE e.mapping_conflict_id IS NOT NULL AND r.repair_tag = 'dangling';
    SELECT count(*) INTO repair_notes
    FROM public.mapping_evidence_repairs r
    JOIN public.mapping_evidence e ON e.id = r.evidence_id
    WHERE e.mapping_conflict_id IS NOT NULL AND r.repair_tag ~ '^(repair|precedence_)';
    RAISE NOTICE 'public.mapping_evidence mapping conflict backfill: % rows copied, % dangling ids kept as repairs, % repair notes kept as repairs',
        copied, dangling, repair_notes;
END
$$;
