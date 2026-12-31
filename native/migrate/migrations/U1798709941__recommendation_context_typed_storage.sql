-- #8272 release 1 of 2: typed storage for events.recommendation_context.
--
-- Additive only: create typed tables, copy every stored JSON value into
-- them, and dual-write / dual-read them from the archive functions. The
-- JSON columns stay as the rollback copy until release 2 drops them.
--
-- Pinned source shape (build_recommendation_context in reading_effort.py):
--   v2: {context_version, selected_candidate, candidate_weights,
--        selected_weight, bandwidth, bandwidth_source, bandwidth_confidence,
--        random_bypass, balanced_neutrality, algorithm_version, control_mode}
--   v1: {context_version, selected_candidate} only.
-- selected_candidate keys: thread_id, issue_id, issue_number, effort_minutes,
--   effort_band, effort_source, effort_confidence, effort_sample_count.
-- candidate_weights entries: candidate_id, weight, reasons, factors.
--
-- Unknown keys/values are refused so no data is silently discarded.

CREATE TABLE IF NOT EXISTS public.event_recommendation_contexts (
    event_id integer PRIMARY KEY REFERENCES public.events(id) ON DELETE CASCADE,
    context_version integer NOT NULL,
    sc_thread_id integer NOT NULL,
    sc_issue_id integer,
    sc_has_issue_number boolean NOT NULL DEFAULT false,
    sc_issue_number text,
    sc_has_effort_minutes boolean NOT NULL DEFAULT false,
    sc_effort_minutes double precision,
    sc_has_effort_band boolean NOT NULL DEFAULT false,
    sc_effort_band text,
    sc_has_effort_source boolean NOT NULL DEFAULT false,
    sc_effort_source text,
    sc_has_effort_confidence boolean NOT NULL DEFAULT false,
    sc_effort_confidence double precision,
    sc_has_effort_sample_count boolean NOT NULL DEFAULT false,
    sc_effort_sample_count integer,
    has_candidate_weights boolean NOT NULL DEFAULT false,
    candidate_weights_is_null boolean NOT NULL DEFAULT true,
    has_selected_weight boolean NOT NULL DEFAULT false,
    selected_weight double precision,
    has_bandwidth boolean NOT NULL DEFAULT false,
    bandwidth text,
    has_bandwidth_source boolean NOT NULL DEFAULT false,
    bandwidth_source text,
    has_bandwidth_confidence boolean NOT NULL DEFAULT false,
    bandwidth_confidence double precision,
    has_random_bypass boolean NOT NULL DEFAULT false,
    random_bypass boolean,
    has_balanced_neutrality boolean NOT NULL DEFAULT false,
    balanced_neutrality boolean,
    has_algorithm_version boolean NOT NULL DEFAULT false,
    algorithm_version text,
    has_control_mode boolean NOT NULL DEFAULT false,
    control_mode text
);

CREATE TABLE IF NOT EXISTS public.event_recommendation_context_candidate_weights (
    event_id integer NOT NULL,
    position integer NOT NULL,
    candidate_id integer NOT NULL,
    weight double precision NOT NULL,
    reasons text[] NOT NULL,
    factors text[] NOT NULL,
    CONSTRAINT event_rec_ctx_candidate_weights_pkey PRIMARY KEY (event_id, position),
    CONSTRAINT event_rec_ctx_candidate_weights_event_fkey
        FOREIGN KEY (event_id) REFERENCES public.event_recommendation_contexts(event_id)
        ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS ix_event_rec_ctx_candidate_weights_event
    ON public.event_recommendation_context_candidate_weights USING btree (event_id);

CREATE TABLE IF NOT EXISTS public.reader_history_event_recommendation_contexts (
    history_record_id bigint PRIMARY KEY REFERENCES public.reader_history_records(id) ON DELETE CASCADE,
    context_version integer NOT NULL,
    sc_thread_id integer NOT NULL,
    sc_issue_id integer,
    sc_has_issue_number boolean NOT NULL DEFAULT false,
    sc_issue_number text,
    sc_has_effort_minutes boolean NOT NULL DEFAULT false,
    sc_effort_minutes double precision,
    sc_has_effort_band boolean NOT NULL DEFAULT false,
    sc_effort_band text,
    sc_has_effort_source boolean NOT NULL DEFAULT false,
    sc_effort_source text,
    sc_has_effort_confidence boolean NOT NULL DEFAULT false,
    sc_effort_confidence double precision,
    sc_has_effort_sample_count boolean NOT NULL DEFAULT false,
    sc_effort_sample_count integer,
    has_candidate_weights boolean NOT NULL DEFAULT false,
    candidate_weights_is_null boolean NOT NULL DEFAULT true,
    has_selected_weight boolean NOT NULL DEFAULT false,
    selected_weight double precision,
    has_bandwidth boolean NOT NULL DEFAULT false,
    bandwidth text,
    has_bandwidth_source boolean NOT NULL DEFAULT false,
    bandwidth_source text,
    has_bandwidth_confidence boolean NOT NULL DEFAULT false,
    bandwidth_confidence double precision,
    has_random_bypass boolean NOT NULL DEFAULT false,
    random_bypass boolean,
    has_balanced_neutrality boolean NOT NULL DEFAULT false,
    balanced_neutrality boolean,
    has_algorithm_version boolean NOT NULL DEFAULT false,
    algorithm_version text,
    has_control_mode boolean NOT NULL DEFAULT false,
    control_mode text
);

CREATE TABLE IF NOT EXISTS public.reader_history_event_recommendation_context_candidate_weights (
    history_record_id bigint NOT NULL,
    position integer NOT NULL,
    candidate_id integer NOT NULL,
    weight double precision NOT NULL,
    reasons text[] NOT NULL,
    factors text[] NOT NULL,
    CONSTRAINT reader_history_event_rec_ctx_cw_pkey PRIMARY KEY (history_record_id, position),
    CONSTRAINT reader_history_event_rec_ctx_cw_record_fkey
        FOREIGN KEY (history_record_id) REFERENCES public.reader_history_event_recommendation_contexts(history_record_id)
        ON DELETE CASCADE
);
