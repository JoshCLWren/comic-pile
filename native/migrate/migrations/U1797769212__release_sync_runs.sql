-- Durable record of every scheduled release-sync cron run (#7405).
--
-- Vercel Hobby log retention is one hour, so the runtime log cannot answer
-- "did last night's run happen, and what did it do?". One row per cron
-- invocation keeps the summary counts and failures behind the existing
-- authenticated GET /api/v2/releases/sync/status read.
CREATE TABLE public.release_sync_runs (
    id bigserial PRIMARY KEY,
    started_at timestamp with time zone NOT NULL,
    finished_at timestamp with time zone NOT NULL,
    status text NOT NULL,
    success boolean NOT NULL,
    users_total integer NOT NULL,
    users_processed integer NOT NULL,
    users_failed integer NOT NULL,
    users_deferred integer NOT NULL,
    truncated boolean NOT NULL,
    duration_ms bigint NOT NULL,
    total_sources bigint NOT NULL,
    enabled_sources bigint NOT NULL,
    checked_sources bigint NOT NULL,
    successful_sources bigint NOT NULL,
    failed_sources bigint NOT NULL,
    issues_checked bigint NOT NULL,
    created_issues bigint NOT NULL,
    reused_issues bigint NOT NULL,
    future_skips bigint NOT NULL,
    unknown_date_skips bigint NOT NULL,
    conflicts bigint NOT NULL,
    issue_failures bigint NOT NULL,
    excluded_sources bigint NOT NULL,
    skipped_sources bigint NOT NULL,
    excluded_issues bigint NOT NULL,
    deferred_sources bigint NOT NULL,
    failures jsonb NOT NULL DEFAULT '[]'::jsonb,
    user_failures jsonb NOT NULL DEFAULT '[]'::jsonb
);

CREATE INDEX ix_release_sync_runs_started_at
    ON public.release_sync_runs USING btree (started_at DESC, id DESC);
