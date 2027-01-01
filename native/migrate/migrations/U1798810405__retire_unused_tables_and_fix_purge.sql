-- Retire the old delivery, duplicate reconciliation, taste and alarm stores.
-- The optional staging table only exists on databases with the manual import.
-- Acquire locks before checking contents so an intervening write cannot be lost.
SET LOCAL lock_timeout = '5s';
SET LOCAL TIME ZONE 'UTC';
LOCK TABLE public.delivery_record_metadata,
    public.delivery_records,
    public.issue_duplicate_reconciliation_duplicate_issues,
    public.issue_duplicate_reconciliation_moved_events,
    public.issue_duplicate_reconciliation_moved_list_entries,
    public.issue_duplicate_reconciliation_moved_mappings,
    public.issue_duplicate_reconciliation_suppressed_issues,
    public.issue_duplicate_reconciliation_undo_issues,
    public.issue_duplicate_reconciliation_warnings,
    public.issue_duplicate_reconciliations,
    public.performance_metrics,
    public.taste_signals,
    public.perf_alarm_counters,
    public.perf_alarm_incidents IN ACCESS EXCLUSIVE MODE;

DO $retire$
BEGIN
    IF to_regclass('public._mignolaverse_import_stage') IS NOT NULL THEN
        LOCK TABLE public._mignolaverse_import_stage IN ACCESS EXCLUSIVE MODE;
        IF EXISTS (SELECT FROM public._mignolaverse_import_stage) THEN
            RAISE EXCEPTION 'Mignolaverse import still has staged data';
        END IF;
    END IF;

    IF EXISTS (SELECT FROM public.delivery_record_metadata) THEN
        RAISE EXCEPTION 'Refusing to drop nonempty delivery_record_metadata';
    END IF;
    IF EXISTS (SELECT FROM public.delivery_records) THEN
        RAISE EXCEPTION 'Refusing to drop nonempty delivery_records';
    END IF;
    IF EXISTS (SELECT FROM public.issue_duplicate_reconciliation_duplicate_issues) THEN
        RAISE EXCEPTION 'Refusing to drop nonempty issue_duplicate_reconciliation_duplicate_issues';
    END IF;
    IF EXISTS (SELECT FROM public.issue_duplicate_reconciliation_moved_events) THEN
        RAISE EXCEPTION 'Refusing to drop nonempty issue_duplicate_reconciliation_moved_events';
    END IF;
    IF EXISTS (SELECT FROM public.issue_duplicate_reconciliation_moved_list_entries) THEN
        RAISE EXCEPTION 'Refusing to drop nonempty issue_duplicate_reconciliation_moved_list_entries';
    END IF;
    IF EXISTS (SELECT FROM public.issue_duplicate_reconciliation_moved_mappings) THEN
        RAISE EXCEPTION 'Refusing to drop nonempty issue_duplicate_reconciliation_moved_mappings';
    END IF;
    IF EXISTS (SELECT FROM public.issue_duplicate_reconciliation_suppressed_issues) THEN
        RAISE EXCEPTION 'Refusing to drop nonempty issue_duplicate_reconciliation_suppressed_issues';
    END IF;
    IF EXISTS (SELECT FROM public.issue_duplicate_reconciliation_undo_issues) THEN
        RAISE EXCEPTION 'Refusing to drop nonempty issue_duplicate_reconciliation_undo_issues';
    END IF;
    IF EXISTS (SELECT FROM public.issue_duplicate_reconciliation_warnings) THEN
        RAISE EXCEPTION 'Refusing to drop nonempty issue_duplicate_reconciliation_warnings';
    END IF;
    IF EXISTS (SELECT FROM public.issue_duplicate_reconciliations) THEN
        RAISE EXCEPTION 'Refusing to drop nonempty issue_duplicate_reconciliations';
    END IF;
    IF EXISTS (SELECT FROM public.performance_metrics) THEN
        RAISE EXCEPTION 'Refusing to drop nonempty performance_metrics';
    END IF;
    IF EXISTS (SELECT FROM public.taste_signals) THEN
        RAISE EXCEPTION 'Refusing to drop nonempty taste_signals';
    END IF;

    -- Accept a fresh schema or the exact retired alarm data audited on Jan 1.
    -- All six incident references were closed on GitHub. Reject new activity.
    PERFORM set_config('TimeZone', 'UTC', true);
    IF EXISTS (SELECT FROM public.perf_alarm_counters)
       OR EXISTS (SELECT FROM public.perf_alarm_incidents) THEN
        IF (SELECT md5(string_agg(to_jsonb(c)::text, ',' ORDER BY to_jsonb(c)::text COLLATE "C"))
            FROM public.perf_alarm_counters c) IS DISTINCT FROM '062ab131002dec64cbb5f24b55a2bd5c'
        OR (SELECT md5(string_agg(to_jsonb(i)::text, ',' ORDER BY to_jsonb(i)::text COLLATE "C"))
            FROM public.perf_alarm_incidents i) IS DISTINCT FROM 'b883f0bf6523a7f6aed061d2f6a18ed6' THEN
            RAISE EXCEPTION 'Unexpected perf alarm data, review before retiring';
        END IF;
    END IF;
END;
$retire$;

CREATE OR REPLACE FUNCTION public.purge_account(p_user_id integer, p_reason text)
RETURNS jsonb
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = pg_catalog, public
AS $$
DECLARE
    v_thread_ids integer[];
    v_issue_ids integer[];
    v_threads integer;
    v_history integer;
    v_purge_id bigint;
BEGIN
    IF p_reason IS NULL OR btrim(p_reason) = '' THEN
        RAISE EXCEPTION 'purge_account needs a reason' USING ERRCODE = 'invalid_parameter_value';
    END IF;
    IF NOT EXISTS (SELECT 1 FROM public.users WHERE id = p_user_id) THEN
        RAISE EXCEPTION 'purge_account: user % does not exist', p_user_id
            USING ERRCODE = 'no_data_found';
    END IF;
    -- A shared definition that other readers adopted is not private data.
    IF EXISTS (
        SELECT 1
        FROM public.global_cbl_definitions d
        JOIN public.global_cbl_definition_adoptions a ON a.definition_id = d.id
        WHERE d.authority_user_id = p_user_id AND a.user_id <> p_user_id
    ) THEN
        RAISE EXCEPTION 'purge_account: user % authors a definition that other readers adopted', p_user_id
            USING ERRCODE = 'restrict_violation';
    END IF;

    INSERT INTO public.account_purges (reason) VALUES (p_reason)
    RETURNING id INTO v_purge_id;
    PERFORM set_config('comic_pile.account_purge', 'on', true);

    SELECT COALESCE(array_agg(t.id), '{}') INTO v_thread_ids
    FROM public.threads t WHERE t.user_id = p_user_id;
    SELECT COALESCE(array_agg(i.id), '{}') INTO v_issue_ids
    FROM public.issues i WHERE i.thread_id = ANY (v_thread_ids);

    -- History rows go before their threads and comics. ON DELETE SET NULL
    -- would otherwise drop the links that find them.
    DELETE FROM public.reader_history_records r
    WHERE r.user_id = p_user_id
       OR r.thread_id = ANY (v_thread_ids)
       OR r.issue_id = ANY (v_issue_ids);
    GET DIAGNOSTICS v_history = ROW_COUNT;

    -- These references do not cascade from users, so they go first.
    DELETE FROM public.reading_order_items AS item
    USING public.reading_orders AS parent
    WHERE item.reading_order_id = parent.id AND parent.user_id = p_user_id;
    DELETE FROM public.reading_orders WHERE user_id = p_user_id;
    -- Snapshots reference events, which reference threads. Keep the history
    -- cleanup above these deletes so the original links remain available.
    DELETE FROM public.snapshots WHERE user_id = p_user_id;
    DELETE FROM public.events WHERE user_id = p_user_id;
    DELETE FROM public.global_cbl_definitions WHERE authority_user_id = p_user_id;
    DELETE FROM public.threads WHERE user_id = p_user_id;
    GET DIAGNOSTICS v_threads = ROW_COUNT;
    DELETE FROM public.users WHERE id = p_user_id;

    UPDATE public.account_purges
    SET history_rows_removed = v_history
    WHERE id = v_purge_id;
    PERFORM set_config('comic_pile.account_purge', '', true);

    RETURN jsonb_build_object(
        'user_id', p_user_id,
        'threads_removed', v_threads,
        'history_rows_removed', v_history
    );
END;
$$;

DROP TABLE IF EXISTS public._mignolaverse_import_stage RESTRICT;
DROP TABLE public.delivery_record_metadata,
    public.delivery_records,
    public.issue_duplicate_reconciliation_duplicate_issues,
    public.issue_duplicate_reconciliation_moved_events,
    public.issue_duplicate_reconciliation_moved_list_entries,
    public.issue_duplicate_reconciliation_moved_mappings,
    public.issue_duplicate_reconciliation_suppressed_issues,
    public.issue_duplicate_reconciliation_undo_issues,
    public.issue_duplicate_reconciliation_warnings,
    public.issue_duplicate_reconciliations,
    public.performance_metrics,
    public.taste_signals,
    public.perf_alarm_counters,
    public.perf_alarm_incidents RESTRICT;
