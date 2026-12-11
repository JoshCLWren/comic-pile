-- #6293: immutable per-reader personal-state snapshots for shared CBL rollout reconciliation.
--
-- Captures a rollout baseline per adoption (reader + definition) so reconciliation can
-- compare personal state by issue identity without exposing another reader's state.
-- Snapshots are immutable once written.

CREATE TABLE IF NOT EXISTS public.global_cbl_personal_state_snapshots (
    id integer NOT NULL,
    definition_id integer NOT NULL,
    adoption_id integer NOT NULL,
    user_id integer NOT NULL,
    custom_cbl_list_id integer NOT NULL,
    definition_key text NOT NULL,
    captured_at timestamp with time zone NOT NULL DEFAULT now(),
    definition_identity_sequence jsonb NOT NULL DEFAULT '[]'::jsonb,
    personal_state_json jsonb NOT NULL DEFAULT '[]'::jsonb,
    CONSTRAINT global_cbl_personal_state_snapshots_pkey PRIMARY KEY (id),
    CONSTRAINT uq_global_cbl_personal_state_snapshot_adoption UNIQUE (adoption_id)
);

CREATE SEQUENCE IF NOT EXISTS public.global_cbl_personal_state_snapshots_id_seq
    AS integer START WITH 1 INCREMENT BY 1 NO MINVALUE NO MAXVALUE CACHE 1;
ALTER SEQUENCE public.global_cbl_personal_state_snapshots_id_seq OWNED BY public.global_cbl_personal_state_snapshots.id;
ALTER TABLE ONLY public.global_cbl_personal_state_snapshots
    ALTER COLUMN id SET DEFAULT nextval('public.global_cbl_personal_state_snapshots_id_seq'::regclass);

DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'global_cbl_personal_state_snapshots_definition_id_fkey') THEN
        ALTER TABLE ONLY public.global_cbl_personal_state_snapshots
            ADD CONSTRAINT global_cbl_personal_state_snapshots_definition_id_fkey
            FOREIGN KEY (definition_id) REFERENCES public.global_cbl_definitions(id) ON DELETE CASCADE;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'global_cbl_personal_state_snapshots_adoption_id_fkey') THEN
        ALTER TABLE ONLY public.global_cbl_personal_state_snapshots
            ADD CONSTRAINT global_cbl_personal_state_snapshots_adoption_id_fkey
            FOREIGN KEY (adoption_id) REFERENCES public.global_cbl_definition_adoptions(id) ON DELETE CASCADE;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'global_cbl_personal_state_snapshots_user_id_fkey') THEN
        ALTER TABLE ONLY public.global_cbl_personal_state_snapshots
            ADD CONSTRAINT global_cbl_personal_state_snapshots_user_id_fkey
            FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'global_cbl_personal_state_snapshots_custom_cbl_list_id_fkey') THEN
        ALTER TABLE ONLY public.global_cbl_personal_state_snapshots
            ADD CONSTRAINT global_cbl_personal_state_snapshots_custom_cbl_list_id_fkey
            FOREIGN KEY (custom_cbl_list_id) REFERENCES public.custom_cbl_lists(id) ON DELETE CASCADE;
    END IF;
END $$;

CREATE INDEX IF NOT EXISTS ix_global_cbl_personal_state_snapshots_definition
    ON public.global_cbl_personal_state_snapshots (definition_id);
CREATE INDEX IF NOT EXISTS ix_global_cbl_personal_state_snapshots_user
    ON public.global_cbl_personal_state_snapshots (user_id);

CREATE OR REPLACE FUNCTION public.prevent_global_cbl_personal_state_snapshot_mutation()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    RAISE EXCEPTION 'global_cbl_personal_state_snapshots are immutable';
END;
$$;

DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM pg_trigger WHERE tgname = 'tr_global_cbl_personal_state_snapshots_immutable'
    ) THEN
        CREATE TRIGGER tr_global_cbl_personal_state_snapshots_immutable
        BEFORE UPDATE OR DELETE ON public.global_cbl_personal_state_snapshots
        FOR EACH ROW EXECUTE FUNCTION public.prevent_global_cbl_personal_state_snapshot_mutation();
    END IF;
END $$;

-- Backfill rollout snapshots for existing adoptions. Idempotent by adoption_id.
-- Batched per adoption so each INSERT stays under a tight statement_timeout, and
-- the issue-identity lookup uses issue_external_identity_mappings.external_identity_id
-- (indexed) instead of scanning every user issue.
DO $$
DECLARE
    _adoption record;
BEGIN
    FOR _adoption IN
        SELECT a.id, a.definition_id, a.user_id, a.custom_cbl_list_id, d.definition_key
        FROM public.global_cbl_definition_adoptions a
        JOIN public.global_cbl_definitions d ON d.id = a.definition_id
        WHERE NOT EXISTS (
            SELECT 1
            FROM public.global_cbl_personal_state_snapshots s
            WHERE s.adoption_id = a.id
        )
        ORDER BY a.id
    LOOP
        INSERT INTO public.global_cbl_personal_state_snapshots (
            definition_id,
            adoption_id,
            user_id,
            custom_cbl_list_id,
            definition_key,
            captured_at,
            definition_identity_sequence,
            personal_state_json
        )
        VALUES (
            _adoption.definition_id,
            _adoption.id,
            _adoption.user_id,
            _adoption.custom_cbl_list_id,
            _adoption.definition_key,
            now(),
            COALESCE((
                SELECT jsonb_agg(
                    jsonb_build_object(
                        'position', e."position",
                        'external_issue_identity_id', e.external_issue_identity_id,
                        'issue_id', e.issue_id,
                        'identity_key', CASE
                            WHEN e.external_issue_identity_id IS NOT NULL THEN 'identity:' || e.external_issue_identity_id::text
                            WHEN e.issue_id IS NOT NULL THEN 'issue:' || e.issue_id::text
                            ELSE 'position:' || e."position"::text
                        END,
                        'is_checkpoint', e.is_checkpoint,
                        'checkpoint_target_issue_ids', e.checkpoint_target_issue_ids::jsonb,
                        'gate', e.gate
                    ) ORDER BY e."position", e.id
                )
                FROM public.global_cbl_definition_entries e
                WHERE e.definition_id = _adoption.definition_id
            ), '[]'::jsonb),
            COALESCE((
                SELECT jsonb_agg(
                    jsonb_build_object(
                        'identity_key', ident.identity_key,
                        'external_issue_identity_id', ident.external_issue_identity_id,
                        'mapped_issue_id', mapped_issue.id,
                        'read_marker', CASE
                            WHEN mapped_issue.id IS NULL THEN jsonb_build_object('read', false, 'read_at', NULL, 'issue_id', NULL)
                            ELSE jsonb_build_object(
                                'read', (mapped_issue.status = 'read' OR mapped_issue.read_at IS NOT NULL),
                                'read_at', mapped_issue.read_at,
                                'issue_id', mapped_issue.id
                            )
                        END,
                        'rating', t.last_rating,
                        'queue', jsonb_build_object(
                            'thread_id', t.id,
                            'membership', CASE
                                WHEN t.id IS NULL THEN 'absent'
                                WHEN t.status = 'active' THEN 'active'
                                ELSE t.status::text
                            END,
                            'position', CASE WHEN t.status = 'active' THEN t.queue_position ELSE NULL END
                        ),
                        'dependencies', COALESCE(dep.dependency_issue_ids, '[]'::jsonb),
                        'exclusion', jsonb_build_object(
                            'excluded', (cex.id IS NOT NULL),
                            'exclusion_id', cex.id
                        ),
                        'effective_eligibility', CASE
                            WHEN mapped_issue.id IS NULL THEN 'no_issue'
                            WHEN cex.id IS NOT NULL THEN 'excluded'
                            WHEN mapped_issue.status = 'read' OR mapped_issue.read_at IS NOT NULL THEN 'read'
                            WHEN t.status IS DISTINCT FROM 'active' THEN 'inactive_thread'
                            WHEN dep.has_unmet_dependency THEN 'blocked_dependency'
                            ELSE 'eligible'
                        END
                    ) ORDER BY ident."position", ident.identity_key
                )
                FROM (
                    SELECT
                        e."position",
                        e.external_issue_identity_id,
                        e.issue_id,
                        CASE
                            WHEN e.external_issue_identity_id IS NOT NULL THEN 'identity:' || e.external_issue_identity_id::text
                            WHEN e.issue_id IS NOT NULL THEN 'issue:' || e.issue_id::text
                            ELSE 'position:' || e."position"::text
                        END AS identity_key
                    FROM public.global_cbl_definition_entries e
                    WHERE e.definition_id = _adoption.definition_id
                ) ident
                LEFT JOIN LATERAL (
                    (
                        SELECT i.*
                        FROM public.issue_external_identity_mappings m
                        JOIN public.issues i ON i.id = m.issue_id
                        JOIN public.threads th ON th.id = i.thread_id
                        WHERE ident.external_issue_identity_id IS NOT NULL
                          AND m.external_identity_id = ident.external_issue_identity_id
                          AND m.status = 'confirmed'
                          AND th.user_id = _adoption.user_id
                        ORDER BY i.id
                        LIMIT 1
                    )
                    UNION ALL
                    (
                        SELECT i.*
                        FROM public.issues i
                        JOIN public.threads th ON th.id = i.thread_id
                        WHERE ident.external_issue_identity_id IS NULL
                          AND ident.issue_id IS NOT NULL
                          AND i.id = ident.issue_id
                          AND th.user_id = _adoption.user_id
                        LIMIT 1
                    )
                    LIMIT 1
                ) mapped_issue ON TRUE
                LEFT JOIN public.threads t ON t.id = mapped_issue.thread_id
                LEFT JOIN LATERAL (
                    SELECT
                        jsonb_agg(d.target_issue_id ORDER BY d.target_issue_id) FILTER (WHERE d.target_issue_id IS NOT NULL) AS dependency_issue_ids,
                        bool_or(dep_issue.status IS DISTINCT FROM 'read' AND dep_issue.read_at IS NULL) AS has_unmet_dependency
                    FROM public.dependencies d
                    LEFT JOIN public.issues dep_issue ON dep_issue.id = d.target_issue_id
                    WHERE d.source_issue_id = mapped_issue.id
                ) dep ON TRUE
                LEFT JOIN LATERAL (
                    SELECT ce.id
                    FROM public.collection_exclusions ce
                    WHERE ce.user_id = _adoption.user_id
                      AND (
                        (ce.issue_id IS NOT NULL AND ce.issue_id = mapped_issue.id)
                        OR (ce.thread_id IS NOT NULL AND ce.thread_id = mapped_issue.thread_id)
                      )
                    ORDER BY ce.id
                    LIMIT 1
                ) cex ON TRUE
            ), '[]'::jsonb)
        )
        ON CONFLICT (adoption_id) DO NOTHING;
    END LOOP;
END $$;
