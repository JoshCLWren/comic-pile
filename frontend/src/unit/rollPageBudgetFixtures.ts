/**
 * Shared native v2 Roll fixtures for request-budget probes.
 *
 * Deliberately untyped JSON literals so the request recorder can return them
 * directly through the `JsonValue` Responder contract. The enum literals use
 * the frozen v2 vocabulary so `adaptRollV2Bootstrap` accepts each fixture as a
 * faithful payload.
 */
export const bootstrap = {
  session_id: 1,
  user_id: 1,
  current_die: 6,
  manual_die: null,
  pending_thread_id: null,
  last_rolled_result: null,
  session_mode: {
    active_bandwidth: null,
    predicted_bandwidth: null,
    bandwidth_confidence: null,
    bandwidth_source: null,
    bandwidth_version: null,
    active_intent: null,
    predicted_intent: null,
    intent_confidence: null,
    intent_source: null,
    intent_version: null,
    session_mode_correction_guidance: null,
  },
  active_thread: null,
  roll_pool: [],
  snoozed_threads: [],
  snoozed_count: 0,
  last_read: null,
}

// One rollable pooled series for the Roll move-action budget probe (#4276).
// Deliberately untyped JSON literals so the request recorder can return them
// directly through the `JsonValue` Responder contract. The enum literals use
// the frozen v2 vocabulary so `adaptRollV2Bootstrap` accepts the fixture as a
// faithful payload.
const pooledV2Item = {
  thread: { id: 44, title: 'Pooled Saga', tags: [] },
  issue: { id: 401, number: '1' },
  identity: {
    source: 'unavailable' as const,
    canonical_series_id: null,
    state: 'unresolved' as const,
    series_mapping_state: 'unresolved' as const,
  },
  reader: {
    latest_rating: null,
    average_rating: null,
    rating_count: null,
    read_count: null,
    issue_count: null,
    progress_scope: 'thread' as const,
  },
  routes: [{ kind: 'group' as const, name: 'Read next' }],
  overflow_routes_count: 0,
}

/**
 * Faithful native Rust v2 rollback payload: the real shape
 * `adaptRollV2Bootstrap` turns into the retained Roll projection, so a
 * bootstrap refresh in a budget probe exists (and settles) exactly as it
 * would against the lane's real backend.
 */
export const rollV2Bootstrap = {
  ...bootstrap,
  bandwidth: {
    predicted_bandwidth: null,
    active_bandwidth: null,
    confidence: null,
    source: null,
    mode_version: null,
  },
  rollable: [pooledV2Item],
  pool_reason: 'ready' as const,
}

/** Pool-less v2 sibling for probes with no mounted Roll page. */
export const rollV2BootstrapIdle = {
  ...rollV2Bootstrap,
  rollable: [],
}

/** Minimal persisted-cycle graph the detailed diagnostic read returns. */
export const rollCycleGraph = {
  status: 'cycle' as const,
  cycles: [{ message: 'Reading constraint cycle: 142 -> 130', edges: [] }],
  cyclic_issue_ids: [],
  affected_lists: [],
  affected_threads: [],
  repairs: [],
  unresolved_reference_count: 0,
  frontier_audit: null,
}
