-- Normalize delivery_records.metadata_json into typed metadata rows (#7653).
--
-- Step 1 of 2: additive only. This migration creates the typed destination and
-- copies the legacy JSON into it. Nothing here drops, updates or deletes a
-- delivery_records row, and metadata_json stays until the drop issue (#7662)
-- removes it after every reader is cut over.
--
-- There is no writer or reader for delivery_records in native/roll-service at
-- this head: the cross-repository delivery service that owned the ledger was
-- retired with the Python app. metadata_json was a free-form object (default
-- `{}`) with no key inventory, so there are no individual key columns to
-- derive. The pinned shape is a flat JSON object whose values are scalars, one
-- typed row per key. Container values (arrays and objects) and non-object
-- payloads cannot be represented without another JSON column, so they are
-- counted and refused instead of being copied lossily.
--
-- Backfill is set-based and idempotent: INSERT ... SELECT ... ON CONFLICT DO
-- NOTHING. Re-running the copy inserts nothing and never rewrites a row the
-- application already wrote.

DO $delivery_record_metadata_guard$
DECLARE
    malformed bigint;
    first_delivery_id integer;
BEGIN
    SELECT count(*), min(d.id)
    INTO malformed, first_delivery_id
    FROM public.delivery_records d
    CROSS JOIN LATERAL (SELECT d.metadata_json::jsonb AS metadata) AS parsed
    WHERE CASE
        WHEN jsonb_typeof(parsed.metadata) <> 'object' THEN true
        ELSE EXISTS (
            SELECT 1
            FROM jsonb_each(parsed.metadata) AS entry(key, value)
            WHERE jsonb_typeof(entry.value)
                NOT IN ('string', 'number', 'boolean', 'null')
        )
    END;

    IF malformed > 0 THEN
        RAISE EXCEPTION
            'delivery metadata normalization: % delivery_records row(s) do not parse into the typed shape (first delivery id %)',
            malformed, first_delivery_id;
    END IF;
END
$delivery_record_metadata_guard$;

CREATE TABLE public.delivery_record_metadata (
    delivery_record_id integer NOT NULL
        REFERENCES public.delivery_records (id) ON DELETE CASCADE,
    metadata_key text NOT NULL,
    value_type text NOT NULL,
    value_text text,
    value_number numeric,
    value_boolean boolean,
    PRIMARY KEY (delivery_record_id, metadata_key),
    CONSTRAINT ck_delivery_record_metadata_value_type
        CHECK (value_type IN ('string', 'number', 'boolean', 'null')),
    CONSTRAINT ck_delivery_record_metadata_value
        CHECK (
            CASE value_type
                WHEN 'string' THEN value_text IS NOT NULL
                    AND value_number IS NULL
                    AND value_boolean IS NULL
                WHEN 'number' THEN value_text IS NULL
                    AND value_number IS NOT NULL
                    AND value_boolean IS NULL
                WHEN 'boolean' THEN value_text IS NULL
                    AND value_number IS NULL
                    AND value_boolean IS NOT NULL
                WHEN 'null' THEN value_text IS NULL
                    AND value_number IS NULL
                    AND value_boolean IS NULL
                ELSE false
            END
        )
);

-- The primary key leads with delivery_record_id, so it is also the covering
-- index for the foreign key (ADR R3). No reader filters metadata by key yet;
-- add an index with the query that needs one.

INSERT INTO public.delivery_record_metadata (
    delivery_record_id,
    metadata_key,
    value_type,
    value_text,
    value_number,
    value_boolean
)
SELECT
    d.id,
    entry.key,
    CASE jsonb_typeof(entry.value)
        WHEN 'string' THEN 'string'
        WHEN 'number' THEN 'number'
        WHEN 'boolean' THEN 'boolean'
        ELSE 'null'
    END,
    CASE WHEN jsonb_typeof(entry.value) = 'string'
         THEN entry.value #>> '{}' END,
    CASE WHEN jsonb_typeof(entry.value) = 'number'
         THEN (entry.value #>> '{}')::numeric END,
    CASE WHEN jsonb_typeof(entry.value) = 'boolean'
         THEN (entry.value #>> '{}')::boolean END
FROM public.delivery_records d
CROSS JOIN LATERAL (SELECT d.metadata_json::jsonb AS metadata) AS parsed
CROSS JOIN LATERAL jsonb_each(parsed.metadata) AS entry(key, value)
ON CONFLICT DO NOTHING;
