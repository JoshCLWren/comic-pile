-- #8099: give threads.user_id a leading-column index so the ambient cover
-- pool reader can use an index path with enable_seqscan = off. The reader
-- joins threads ON t.id = i.thread_id AND t.user_id = $1; without an index
-- on threads(user_id) the planner has no index path to find a reader's
-- threads and falls back to a sequential scan.
CREATE INDEX ix_threads_user_id ON public.threads (user_id);
