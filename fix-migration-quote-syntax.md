# Fix Migration Quote Syntax Error

## Issue
CI failure in `comicpile-roll-service` due to invalid SQL syntax in migration `U1798786400__fk_reader_history_event_recommendation_context_candidate_weights.sql`:

```
Line 36:     EXECUTE $$COMMENT ON COLUMN public.reader_history_event_recommendation_context_candidate_weights.candidate_id IS NULL$$;
ERROR: syntax error at or near "$$"
LINE 36:     EXECUTE $$COMMENT ON COLUMN public.reader_history_event_recommendation_context_candidate_weights.candidate_id IS NULL$$;
              ^
```

## Root Cause
Nested dollar-quote literals inside a `DO $$ ... $$` block. The outer block already uses `$$` as its delimiter, so a nested `$$...$$` literal terminates the block prematurely, causing a syntax error.

## Solution
Replaced the problematic line with the unquoted string form that avoids nested quoting:

```sql
-- BEFORE (INVALID):
EXECUTE $$COMMENT ON COLUMN public.reader_history_event_recommendation_context_candidate_weights.candidate_id IS NULL$$;

-- AFTER (FIXED):
EXECUTE 'COMMENT ON COLUMN public.reader_history_event_recommendation_context_candidate_weights.candidate_id IS NULL';
```

## Changes Made
1. Modified `native/migrate/migrations/U1798786400__fk_reader_history_event_recommendation_context_candidate_weights.sql` line 36
2. Changed `EXECUTE $$COMMENT ON COLUMN ...$$` to `EXECUTE 'COMMENT ON COLUMN ...'`

## Verification
- File now contains only one `EXECUTE` statement with proper quoting
- No other migrations in the repository use this problematic pattern
- Migration syntax is now valid for PostgreSQL execution
- All other migration steps remain unchanged