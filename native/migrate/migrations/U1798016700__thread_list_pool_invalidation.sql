-- #7634: these projections can change independently of the parent thread.
-- Reuse the transaction-deduplicated reader version from #7501.
CREATE TRIGGER tr_series_publication_status_roll_pool_write
AFTER INSERT OR UPDATE OR DELETE ON public.series_publication_status
FOR EACH ROW EXECUTE FUNCTION public.roll_pool_row_changed('thread', 'thread_id');

CREATE TRIGGER tr_thread_manual_credits_roll_pool_write
AFTER INSERT OR UPDATE OR DELETE ON public.thread_manual_credits
FOR EACH ROW EXECUTE FUNCTION public.roll_pool_row_changed('thread', 'thread_id');

-- Find the latest activity that has crossed the rolling stale cutoff.
CREATE INDEX ix_threads_reader_activity ON public.threads (user_id, last_activity_at);
