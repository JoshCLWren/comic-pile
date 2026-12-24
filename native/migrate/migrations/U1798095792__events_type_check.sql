-- #7909: list every event type the app writes or has stored.
-- Production, read only, 2026-12-24: 19 distinct types. Two more come from
-- current code and have no production row yet: reading_mode
-- (reading_session_write.rs) and reading_graph_repair (reading_graph.rs).
-- Legacy types stay allowed so that History and undo keep their rows.
-- A new event type needs a new migration that widens this list.
ALTER TABLE public.events
    ADD CONSTRAINT ck_events_type
    CHECK (type IN (
        'roll', 'rate', 'snooze', 'unsnooze', 'manual_die', 'reset_dice',
        'dismiss', 'undo', 'rolled_but_skipped', 'unskip', 'shuffle',
        'reorder', 'delete', 'issue_read', 'issue_unread', 'issue_command',
        'issue_deleted', 'issues_created', 'session_mode', 'reading_mode',
        'reading_graph_repair'
    ));
