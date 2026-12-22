-- #7586 Manual creator credits: typed `thread_manual_credits` rows for
-- threads.manual_creator_credits.
--
-- Step 1 of 2 (additive only, owner rule 2026-12-20): this file creates the
-- table, the sync function, the dual-write trigger and the read helper, and
-- copies existing JSON into the table. It drops nothing, alters no existing
-- column and does not rewrite threads. `threads.manual_creator_credits` stays
-- the write column: the trigger mirrors every insert and every update of that
-- column into the typed table in the same transaction, so every writer is
-- dual-writing by construction (same pattern as `mapping_evidence`, #7641).
-- Readers read the typed table through `thread_manual_credits_json` (API
-- responses) or query it directly (creator reads). A separate drop step
-- removes the JSON column after a deploy cycle.
--
-- Shape: one row per (credit, role), ordered by `position`. A credit with no
-- role is one row with `role IS NULL`. `position` is the row ordinal in the
-- thread's credits list, starting at 0. Valid JSON entries are objects with a
-- non-blank string name; roles come from a JSON array of strings or a
-- comma-separated string, are split on commas and trimmed. Invalid entries are
-- ignored, matching `normalize_manual_creator_credits`. Rebuilding the credits
-- from rows groups consecutive rows with the same name into one credit, so
-- credit boundaries and role order round-trip.
--
-- `person_comicvine_id` is reserved for a ComicVine person id and is NULL for
-- manual credits today (ADR R2 external-id). There is no retention column:
-- rows live and die with their owning thread (`ON DELETE CASCADE`).

CREATE TABLE public.thread_manual_credits (
    thread_id integer NOT NULL
        REFERENCES public.threads (id) ON DELETE CASCADE,
    name text NOT NULL,
    role text,
    person_comicvine_id bigint,
    "position" integer NOT NULL,
    PRIMARY KEY (thread_id, "position"),
    CONSTRAINT ck_thread_manual_credits_position CHECK ("position" >= 0),
    CONSTRAINT ck_thread_manual_credits_name CHECK (btrim(name) <> ''),
    CONSTRAINT ck_thread_manual_credits_role
        CHECK (role IS NULL OR btrim(role) <> '')
);

-- ComicVine person ids are provider-owned, never local rows (ADR R2).
COMMENT ON COLUMN public.thread_manual_credits.person_comicvine_id IS 'external-id';

-- The primary key leads with thread_id, so it is also the covering index for
-- the foreign key (ADR R3). Every reader fetches one thread's rows by
-- thread_id and reads them in position order.

-- One thread's credits as rows. It reads no table, so a schema dump may
-- create it before the tables exist. Returns rows in credit order, then role
-- order, with `position` the 0-based row ordinal.
CREATE FUNCTION public.thread_manual_credits_parse(p_credits json)
RETURNS TABLE (name text, role text, "position" integer)
LANGUAGE sql IMMUTABLE AS $$
    WITH doc AS (
        SELECT CASE WHEN jsonb_typeof(p_credits::jsonb) = 'array'
                    THEN p_credits::jsonb
                    ELSE '[]'::jsonb END AS credits
    ),
    valid_credits AS (
        SELECT c.ord AS credit_ord, c.value AS item
        FROM doc,
             jsonb_array_elements(doc.credits) WITH ORDINALITY AS c(value, ord)
        WHERE jsonb_typeof(c.value) = 'object'
          AND jsonb_typeof(c.value -> 'name') = 'string'
          AND btrim(c.value ->> 'name', E' \t\r\n') <> ''
    ),
    credit_roles AS (
        SELECT v.credit_ord, v.item, r.role_ord,
               btrim(r.role, E' \t\r\n') AS role
        FROM valid_credits v
        JOIN LATERAL (
            SELECT e.ord AS role_ord, e.value #>> '{}' AS role
            FROM jsonb_array_elements(
                     CASE WHEN jsonb_typeof(v.item -> 'roles') = 'array'
                          THEN v.item -> 'roles'
                          ELSE '[]'::jsonb END
                 ) WITH ORDINALITY AS e(value, ord)
            WHERE jsonb_typeof(e.value) = 'string'
            UNION ALL
            SELECT p.ord, p.value
            FROM unnest(string_to_array(v.item ->> 'roles', ','))
                 WITH ORDINALITY AS p(value, ord)
            WHERE jsonb_typeof(v.item -> 'roles') = 'string'
        ) r ON TRUE
        WHERE r.role IS NOT NULL
          AND btrim(r.role, E' \t\r\n') <> ''
    ),
    rows_in_order AS (
        SELECT cr.credit_ord, cr.item, cr.role_ord, cr.role
        FROM credit_roles cr
        UNION ALL
        SELECT v.credit_ord, v.item, 0, NULL::text
        FROM valid_credits v
        WHERE NOT EXISTS (
            SELECT 1 FROM credit_roles cr WHERE cr.credit_ord = v.credit_ord
        )
    )
    SELECT r.item ->> 'name' AS name,
           r.role,
           (row_number() OVER (ORDER BY r.credit_ord, r.role_ord))::integer - 1 AS "position"
    FROM rows_in_order r;
$$;

-- Replace one thread's typed rows from its JSON column. Used by the trigger.
CREATE FUNCTION public.thread_manual_credits_sync(p_thread_id integer, p_credits json)
RETURNS void
LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM public.thread_manual_credits WHERE thread_id = p_thread_id;
    INSERT INTO public.thread_manual_credits
        (thread_id, name, role, person_comicvine_id, "position")
    SELECT p_thread_id, parsed.name, parsed.role, NULL, parsed."position"
    FROM public.thread_manual_credits_parse(p_credits) AS parsed;
END
$$;

-- Dual write: every insert of a thread and every update of its JSON column
-- keeps the typed rows in step with the JSON column in the same transaction.
CREATE FUNCTION public.threads_manual_creator_credits_trigger() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM public.thread_manual_credits_sync(NEW.id, NEW.manual_creator_credits);
    RETURN NULL;
END
$$;

CREATE TRIGGER tr_threads_manual_creator_credits
    AFTER INSERT OR UPDATE OF manual_creator_credits ON public.threads
    FOR EACH ROW EXECUTE FUNCTION public.threads_manual_creator_credits_trigger();

-- The read path: rebuild one thread's credits array from the typed rows.
-- Consecutive rows with the same name form one credit; roles keep position
-- order. A thread with no rows reads as `[]`, exactly like the legacy default.
-- PL/pgSQL, not SQL: a schema dump creates functions before tables, and a
-- SQL-language body is checked against its tables when it is created.
CREATE FUNCTION public.thread_manual_credits_json(p_thread_id integer)
RETURNS json
LANGUAGE plpgsql STABLE AS $$
DECLARE
    result json;
BEGIN
    WITH ordered AS (
        SELECT name, role, "position",
               CASE WHEN name IS NOT DISTINCT FROM
                         lag(name) OVER (ORDER BY "position")
                    THEN 0 ELSE 1 END AS starts_credit
        FROM public.thread_manual_credits
        WHERE thread_id = p_thread_id
    ),
    runs AS (
        SELECT name, role, "position",
               sum(starts_credit) OVER (ORDER BY "position") AS credit_run
        FROM ordered
    ),
    credits AS (
        SELECT credit_run,
               min("position") AS first_position,
               min(name) AS name,
               COALESCE(
                   json_agg(role ORDER BY "position") FILTER (WHERE role IS NOT NULL),
                   '[]'::json
               ) AS roles
        FROM runs
        GROUP BY credit_run
    )
    SELECT COALESCE(
               json_agg(
                   json_build_object('name', name, 'roles', roles)
                   ORDER BY first_position
               ),
               '[]'::json
           )
    INTO result
    FROM credits;
    RETURN result;
END
$$;

-- Backfill. Set-based and idempotent: a rerun inserts nothing and never
-- rewrites a row the trigger already wrote.
INSERT INTO public.thread_manual_credits
    (thread_id, name, role, person_comicvine_id, "position")
SELECT t.id, parsed.name, parsed.role, NULL, parsed."position"
FROM public.threads t
CROSS JOIN LATERAL public.thread_manual_credits_parse(t.manual_creator_credits) AS parsed
ON CONFLICT (thread_id, "position") DO NOTHING;
