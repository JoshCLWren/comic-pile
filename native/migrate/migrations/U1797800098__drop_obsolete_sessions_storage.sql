-- #5886: final removal of obsolete reading-session storage.
--
-- Every durable reader-owned value that used to live in `sessions` was moved
-- off the session lifecycle before this migration:
--   * reading/rating history is `events`, owned by `events.user_id`;
--   * per-action undo evidence is keyed by user/event/operation identity
--     (`snapshots` lost its session linkage in U1797309613);
--   * pending Roll offers, snoozes and die state are derived from events
--     (#3230/#4350);
--   * reading-mode state is event-sourced (U1797453837 backfill).
--
-- The remaining `sessions` columns were ephemeral operational state (pending
-- pointers, snooze list, inferred bandwidth/timezone), and no mounted route
-- reads or writes the table. `events.session_id` is legacy linkage that no
-- writer stamps. Drop the trigger's session branches first so neither the
-- function nor the trigger's `UPDATE OF` list depends on the column being
-- removed.

CREATE OR REPLACE FUNCTION public.assign_event_owner() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
        DECLARE inferred_owner integer;
        BEGIN
            IF TG_OP = 'INSERT' THEN
                -- Most direct Mark Read, issue, and queue events already carry
                -- an owned thread/issue. Deletions with no surviving references
                -- pass user_id explicitly.
                IF NEW.thread_id IS NOT NULL THEN
                    SELECT user_id INTO inferred_owner
                    FROM threads WHERE id = NEW.thread_id;
                ELSIF NEW.issue_id IS NOT NULL THEN
                    SELECT t.user_id INTO inferred_owner
                    FROM issues i JOIN threads t ON t.id = i.thread_id
                    WHERE i.id = NEW.issue_id;
                ELSIF NEW.selected_thread_id IS NOT NULL THEN
                    SELECT user_id INTO inferred_owner
                    FROM threads WHERE id = NEW.selected_thread_id;
                ELSIF NEW.source_roll_event_id IS NOT NULL THEN
                    SELECT user_id INTO inferred_owner
                    FROM events WHERE id = NEW.source_roll_event_id;
                END IF;
                IF inferred_owner IS NOT NULL AND NEW.user_id IS NOT NULL
                   AND NEW.user_id <> inferred_owner THEN
                    RAISE EXCEPTION 'event owner conflicts with owning reference'
                        USING ERRCODE = '23514';
                END IF;
                NEW.user_id := COALESCE(NEW.user_id, inferred_owner);
                IF NEW.user_id IS NULL THEN
                    RAISE EXCEPTION 'event requires an owner or an owned reference'
                        USING ERRCODE = '23502';
                END IF;
            ELSE
                -- Ownership is established on insert and never inferred or
                -- reassigned later. A recorded owner must never move to a
                -- different reader.
                IF NEW.user_id IS DISTINCT FROM OLD.user_id THEN
                    RAISE EXCEPTION 'event ownership is immutable'
                        USING ERRCODE = '23514';
                END IF;
            END IF;
            -- A compound event may carry several references. The first
            -- determines a missing owner, but *every* existing reference
            -- must agree with that owner to prevent cross-reader linkage.
            -- Unattributed historical rows stay outside owner projections.
            IF NEW.user_id IS NOT NULL THEN
                IF EXISTS (
                    SELECT 1 FROM threads t
                    WHERE t.id = NEW.thread_id AND t.user_id <> NEW.user_id
                ) OR EXISTS (
                    SELECT 1 FROM issues i JOIN threads t ON t.id = i.thread_id
                    WHERE i.id = NEW.issue_id AND t.user_id <> NEW.user_id
                ) OR EXISTS (
                    SELECT 1 FROM threads t
                    WHERE t.id = NEW.selected_thread_id AND t.user_id <> NEW.user_id
                ) OR EXISTS (
                    SELECT 1 FROM events source
                    WHERE source.id = NEW.source_roll_event_id
                      AND source.user_id IS NOT NULL
                      AND source.user_id <> NEW.user_id
                ) THEN
                    RAISE EXCEPTION 'event references data owned by another user'
                        USING ERRCODE = '23514';
                END IF;
            END IF;
            RETURN NEW;
        END;
        $$;

DROP TRIGGER IF EXISTS trg_assign_event_owner ON public.events;
CREATE TRIGGER trg_assign_event_owner
    BEFORE INSERT OR UPDATE OF user_id, thread_id, issue_id, selected_thread_id,
        source_roll_event_id
    ON public.events
    FOR EACH ROW EXECUTE FUNCTION public.assign_event_owner();

ALTER TABLE public.events DROP CONSTRAINT IF EXISTS events_session_id_fkey;
-- Dropping the column also drops its dependent session indexes
-- (ix_event_session_id, ix_event_session_latest_action,
-- ix_event_session_type_die_after, ix_event_session_type_timestamp).
ALTER TABLE public.events DROP COLUMN IF EXISTS session_id;

DROP TABLE IF EXISTS public.sessions;
