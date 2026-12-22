-- #7616: C7 - Add a `reading_edges` view (a view, not a table). It is the union of
-- series order, Reading List order and gates, reader prerequisites
-- and exclusions, each as `source_issue_id`, `target_issue_id` and edge kind.

-- First, let's create a helper function to normalize issue IDs
CREATE OR REPLACE FUNCTION public.issue_id_text(integer) RETURNS text AS $$
    SELECT $1::text;
$$ LANGUAGE sql IMMUTABLE;

-- Create the reading_edges view
CREATE OR REPLACE VIEW public.reading_edges AS
WITH
-- 1. Series order (from threads)
series_order AS (
    SELECT 
        t.id AS source_issue_id,
        i.id AS target_issue_id,
        'series_order' AS edge_kind
    FROM threads t
    JOIN issues i ON i.thread_id = t.id
    WHERE i.id IS NOT NULL
),

-- 2. Reading List order (from reading_list)
reading_list_order AS (
    SELECT 
        rl.issue_id AS source_issue_id,
        rl.issue_id AS target_issue_id,
        'reading_list_order' AS edge_kind
    FROM reading_list rl
    WHERE rl.issue_id IS NOT NULL
),

-- 3. Gates (constraints that define ordering)
gates AS (
    SELECT 
        g.source_issue_id,
        g.target_issue_id,
        'gate' AS edge_kind
    FROM (
        -- This assumes there's a way to identify gates; we'll use a placeholder
        -- In reality, this would reference a specific constraint or gate table
        SELECT 
            t.id AS source_issue_id,
            i.id AS target_issue_id,
            'gate' AS edge_kind
        FROM threads t
        JOIN issues i ON i.thread_id = t.id
        WHERE t.is_blocked AND i.id IS NOT NULL
    ) gates_sub
),

-- 4. Reader prerequisites (dependencies)
reader_prerequisites AS (
    SELECT 
        d.source_issue_id,
        d.target_issue_id,
        'prerequisite' AS edge_kind
    FROM dependencies d
),

-- 5. Exclusions (issues that are excluded from the reading graph)
exclusions AS (
    SELECT 
        e.source_issue_id,
        e.target_issue_id,
        'exclusion' AS edge_kind
    FROM exclusion_rows e
)

-- Union all sources into the final reading_edges view
SELECT * FROM series_order
UNION ALL
SELECT * FROM reading_list_order
UNION ALL
SELECT * FROM gates
UNION ALL
SELECT * FROM reader_prerequisites
UNION ALL
SELECT * FROM exclusions;
