import type { components } from '../generated/openapi'

/** Bulk exclusion provenance attached to an excluded queue thread (issue #5435). */
export interface ThreadQueueExclusionGroup {
  id: number
  source_kind: 'reading_list' | 'reading_plan' | 'crossover'
  source_id: number
  source_name: string
}

/**
 * Represents a thread in list view (QueuePage).
 *
 * A deliberate subset of Thread — the list endpoint does not return
 * detail-only fields like reading_progress, next_unread_issue_id,
 * last_rating, or is_test to reduce payload
 * size for large lists.
 */
/** Issue-level Queue browse filter (#6204). */
export type QueueBrowseFilter = 'all' | 'unmapped' | 'missing_cover'

/** One exact issue surfaced by a Queue maintenance filter. */
export interface ThreadMaintenanceIssue {
  issue_id: number
  issue_number: string
  status: string
  has_confirmed_identity: boolean
  cover_image_url: string | null
}

/** Per-series unmapped / missing-cover counts and direct-access issue rows. */
export interface ThreadMaintenanceSummary {
  unmapped_issue_count: number
  mapped_missing_cover_count: number
  missing_cover_issue_count: number
  affected_issue_count: number
  affected_issues: ThreadMaintenanceIssue[]
  affected_issue_limit_reached: boolean
}

export type ThreadListItem = Omit<components['schemas']['QueueThreadListItem'], 'format'> & {
  queue_exclusion_group?: ThreadQueueExclusionGroup | null
  /** Native maintenance projection for the Queue browse filters (#6204). */
  maintenance?: ThreadMaintenanceSummary | null
  /**
   * Derived series cover from the native `/api/v2/threads` projection (#5433):
   * the next unread confirmed issue's provider CDN URL, else the first confirmed
   * issue with a cover. Null when no confirmed cover exists. Not yet in the
   * Python-generated schema, so it is declared here until the native contract
   * replaces it.
   */
  series_cover_image_url?: string | null
}

export interface BulkQueueExclusionRequest {
  thread_ids: number[]
  source?: {
    kind: 'reading_list' | 'reading_plan' | 'crossover'
    id: number
    name: string
  }
}

export interface BulkQueueExclusionResponse {
  group: {
    id: number
    source_kind: 'reading_list' | 'reading_plan' | 'crossover'
    source_id: number
    source_name: string
    created_at: string
  } | null
  excluded_thread_ids: number[]
}

export interface BulkQueueRestoreResponse {
  restored_thread_ids: number[]
}

/**
 * Represents a comic thread/series
 */
// The backend column remains inert until #6087 retires it; hide the generated
// field at the frontend boundary so no consumer can reintroduce it.
export type Thread = Omit<components['schemas']['ThreadResponse'], 'format'>

/**
 * Thread response with roll reconciliation (formerly from POST /v1/rate/ #2720,
 * now from PATCH /api/v2/issues/{issue_id} via native Rust).
 *
 * The rate contract is additive: it keeps every `ThreadResponse` top-level
 * field so a rate result stays thread-shaped wherever it is cached, and adds
 * the `roll_reconciliation.session last-read` record built from committed
 * post-rate state. Typing the mutation response here keeps the reconciliation
 * data on the wire instead of dropping it at the service boundary.
 */
export type RateResponsePayload = Omit<components['schemas']['ThreadResponse'], 'format'> & {
  /** Actual read time of the issue returned by the native v2 writer. */
  rated_issue_read_at?: string | null
  /** Committed logical die after a Roll-offer rating; null for direct reads. */
  die_after?: number | null
  roll_reconciliation?: {
    last_read: RollLastReadPayload
  }
}

/** The session last-read record shared by the v2 bootstrap and rate responses. */
export type RollLastReadPayload = {
  issue_id?: number | null
  issue_number?: string | null
  thread_id?: number | null
  thread_title?: string | null
  read_at?: string | null
  cover_url?: string | null
}

/** Optional canonical-series reader context the last-read strip may join with. */
export interface LastReadSeriesStats {
  /** Canonical-series average rating, or null while identity/stats are unavailable. */
  averageRating: number | null
  /** Number of the reader's ratings contributing to the average. */
  ratingCount: number | null
  /** Issues the reader has read in the canonical series, or thread-scope count. */
  readCount: number | null
  /** Full stored provider/catalog run length; never an owned-issue proxy. */
  issueCount: number | null
  /** Which scope `readCount`/`issueCount` describe. */
  scope: 'canonical_series_run' | 'thread'
}

/**
 * Read the manual creator credits off a thread-shaped object without a cast.
 *
 * The generated client schema is regenerated from the OpenAPI document, and
 * the checked-in copy can lag behind the server's live response. Rather than
 * asserting the field away at each call site, normalize it through this helper
 * so the read is centralized. The server always returns the column (it
 * defaults to an empty list), so an absent value is treated as an empty list.
 *
 * Args:
 *     thread: Any thread-shaped object carrying a manual_creator_credits field.
 *
 * Returns:
 *     The stored manual creator credits, or an empty list when absent.
 */
export function getManualCreatorCreditList(
  thread: { manual_creator_credits?: ManualCreatorCredit[] | null },
): ManualCreatorCredit[] {
  return thread.manual_creator_credits ?? []
}

export interface AuthUser {
  id?: number;
  username: string;
  email?: string;
  /** Present when `/v2/auth/me` reports it; gates admin-only tag controls. */
  is_admin?: boolean;
}

export interface AuthTokens {
  access_token: string;
  refresh_token: string;
}

export interface ThreadQueryParams {
  search?: string;
  sort?: 'position' | 'title' | 'created';
  browse?: 'all' | 'unmapped' | 'missing_cover';
  page_size?: number;
  page_token?: string;
}

export interface ManualCreatorCredit {
  name: string;
  roles: string[];
}

export interface ThreadCreatePayload {
  title: string;
  issues_remaining: number;
  total_issues?: number;
  notes?: string | null;
  manual_creator_credits?: ManualCreatorCredit[];
}

export interface ThreadUpdatePayload {
  title?: string;
  notes?: string | null;
  manual_creator_credits?: ManualCreatorCredit[];
}

/** AIP-134 partial update body for `PATCH /api/v2/threads/{thread_id}`. */
export interface ThreadPatchPayload {
  title?: string;
  issues_remaining?: number | null;
  notes?: string | null;
  manual_creator_credits?: ManualCreatorCredit[] | null;
  is_test?: boolean;
  /** Explicit field mask. Derived from supplied keys when omitted. */
  update_mask?: string[];
  /** Stale-client precondition; 409 with current values on mismatch. */
  expected?: {
    title?: string;
    notes?: string | null;
    manual_creator_credits?: ManualCreatorCredit[];
  };
}

/**
 * How strongly a possible existing volume resembles the candidate series.
 *
 * `same_comicvine_volume` is canonical provider identity; `similar_title` is an
 * uncertain suggestion that never implies identity.
 */
export type PotentialDuplicateMatchType = 'same_comicvine_volume' | 'similar_title';

/** One existing series the Add Series or Edit/Rename forms may be duplicating. */
export interface PotentialDuplicateMatch {
  thread_id: number;
  title: string;
  status: string;
  issues_remaining: number;
  total_issues: number | null;
  /** ComicVine volume the existing series is confirmed as, when known. */
  comicvine_volume_id: number | null;
  /** Confirmed ComicVine publication start year, when known. */
  start_year: number | null;
  match_type: PotentialDuplicateMatchType;
}

export interface CheckPotentialDuplicatesRequest {
  title: string;
  comicvine_volume_id?: number;
  exclude_thread_id?: number;
}

export interface CheckPotentialDuplicatesResponse {
  matches: PotentialDuplicateMatch[];
}

export interface MoveToPositionPayload {
  id: number;
  position: number;
}

/**
 * One rating request for the native issue writer.
 *
 * Only the fields the native `PATCH /api/v2/issues/{issue_id}` contract needs,
 * plus the thread id the reconciliation paths already use. The client retry key
 * is generated by the rating service, so a retry of an unanswered intent
 * replays instead of rating twice.
 */
export interface RatePayload {
  thread_id: number;
  rating: number;
  /** The exact owned issue being rated. */
  issue_id: number;
  /**
   * "roll_offer" finishes the issue Roll offered, so the server applies the
   * Roll completion effects. "direct" is a manual Thread-row rating.
   */
  source: 'direct' | 'roll_offer';
}

export interface UndoPayload {
  sessionId: number;
  snapshotId: number;
}

export interface ReactivateThreadPayload {
  thread_id: number;
  issues_to_add: number;
}

export interface SessionThread {
  id: number;
  title: string;
  notes?: string | null;
  issues_remaining?: number;
  queue_position?: number;
  total_issues?: number | null;
  reading_progress?: string | null;
  issue_id?: number | null;
  issue_number?: string | null;
  /** Alternate overall/story number for the same physical comic (#4652). */
  issue_number_alias?: string | null;
  /** Provider's own issue number, only from a confirmed identity (#4652). */
  provider_issue_number?: string | null;
  next_issue_id?: number | null;
  next_issue_number?: string | null;
  last_rolled_result?: number | null;
  issues_read?: number | null;
  last_rating?: number | null;
  tags?: components['schemas']['TagResponse'][];
}

export type SnoozeCorrectionReason =
  | 'heavy_snooze_shift'
  | 'light_snooze_deflate'
  | 'confidence_degrade'
  | 'no_correction'
  | 'clarification_needed'

export interface SnoozeCorrectionInfo {
  bandwidth_changed: boolean;
  active_bandwidth: ReadingBandwidth | null;
  active_confidence: number | null;
  predicted_bandwidth: ReadingBandwidth | null;
  reason_code: SnoozeCorrectionReason;
  suggest_clarification: boolean;
}

/** Client view of the Snooze response used to decide clarification UI. */
export interface SnoozeSessionResponse {
  current_die: number;
  pending_thread_id: number | null;
  reading_mode_suggested: boolean;
  correction: SnoozeCorrectionInfo | null;
}

export type ReadingBandwidth = 'light' | 'balanced' | 'deep'
export type ReadingIntent = 'balanced' | 'momentum' | 'familiar' | 'explore' | 'random'
export type ReadingModeSource = 'quiz' | 'manual'

export type BandwidthSource = 'manual' | 'inferred' | 'snooze' | 'quiz' | null
export type IntentSource = 'manual' | 'inferred' | 'snooze' | 'quiz' | null

export type SessionModeCorrectionGuidance = Record<string, string>

/**
 * Canonical session reading-mode snapshot carried by the Roll bootstrap. All
 * fields are null when the session is in the legacy default state. Roll and
 * API-client consumers must stay on this single shape.
 */
export interface SessionMode {
  active_bandwidth: ReadingBandwidth | string | null
  predicted_bandwidth: ReadingBandwidth | string | null
  bandwidth_confidence: number | null
  bandwidth_source: BandwidthSource
  bandwidth_version: string | null
  active_intent: ReadingIntent | string | null
  predicted_intent: ReadingIntent | string | null
  intent_confidence: number | null
  intent_source: IntentSource
  intent_version: string | null
  session_mode_correction_guidance: SessionModeCorrectionGuidance | null
}

export interface ReadingModeState {
  bandwidth: ReadingBandwidth | null
  intent: ReadingIntent | null
  source: ReadingModeSource | null
  suggested: boolean
}

export interface QuizAnswerOption {
  id: string
  label: string
  bandwidth?: ReadingBandwidth | null
  intent?: ReadingIntent | null
}

export interface QuizQuestion {
  id: string
  prompt: string
  answers: QuizAnswerOption[]
}

export interface SessionEvent {
  id: number;
  timestamp: string;
  type: string;
  thread_title?: string | null;
  thread_deleted?: boolean | null;
  issue_number?: string | null;
  rating?: number | null;
  result?: number | null;
  die?: number | null;
  queue_move?: string | null;
}

export interface SessionSnapshot {
  id: number;
  session_id?: number;
  description?: string | null;
  created_at: string;
  event_id?: number | null;
}

export type SessionSnapshotsResponse = components['schemas']['SessionSnapshotsResponse'];

export interface SessionDetails {
  session_id: number;
  started_at: string;
  ended_at: string | null;
  start_die: number;
  current_die: number;
  ladder_path: string;
  narrative_summary: Record<string, string[]>;
  events: SessionEvent[];
}

// Preserve the Queue's established item projection while adopting the native
// response's generated whole-collection match total (#3614). The field is
// optional because completed/excluded reads and the frozen Python schema omit it.
export type ThreadListResponse = Omit<
  components['schemas']['QueueThreadListResponse'],
  'threads'
> &
  Pick<components['schemas']['ThreadListResponse'], 'filtered_count'> & {
    // The stored format column is inert until #6087 retires the backend
    // contract, so hide it at the frontend transport boundary. The maintenance
    // projection is a native extension of the generated schema (#6204).
    threads: ThreadListItem[]
  }

// The session index and current-session wire types were retired with the
// legacy session surface (#4839, #4343); supported reads use the
// resource-shaped v2 details/snapshot contracts above.

export type BlockingDependency = components['schemas']['BlockingDependency']

export type BlockingInfoResponse = components['schemas']['BlockingExplanation']

export type BatchBlockingInfoResponse = components['schemas']['BatchBlockingExplanationResponse']

export interface DependencyCreatePayload {
  sourceType?: 'thread' | 'issue';
  sourceId: number;
  targetType?: 'thread' | 'issue';
  targetId: number;
}

/**
 * A single issue within a thread, derived from the generated `IssueResponse`.
 *
 * The server contract is the authority for every transport field; this alias
 * only applies the two presentation normalizations the UI depends on:
 *
 * - `status` is narrowed to the two states the reader UI can act on. The
 *   generated schema types it as a plain string, so a widened contract cannot
 *   silently introduce an unhandled status branch.
 * - `position` is optional because queue- and selector-shaped payloads omit the
 *   reading-order position even though the canonical list response includes it.
 *
 * Do not replace this with a standalone interface: the duplicate-authority
 * guard (`tests/test_frontend_server_contract_types.py`) fails when a
 * handwritten object shape reuses a generated schema name.
 */
export type Issue = Omit<components['schemas']['IssueResponse'], 'status' | 'position'> & {
  /** Current reading status */
  status: 'unread' | 'read';
  /** Canonical one-based reading-order position when supplied by the API */
  position?: number;
  /** Alternate overall/story number for the same physical comic (#4652). */
  issue_number_alias?: string | null;
  /** Authored number with alias when distinct. */
  display_issue_number?: string;
};

/**
 * Paginated issue list, derived from the generated `IssueListResponse`.
 *
 * `issues` is retyped to the narrowed {@link Issue} view model. `next_page_token`
 * is normalized back to a required `string | null` because the pagination
 * consumers read it unconditionally and the Python handler always serializes it
 * (the generated schema marks it optional only because it declares a default).
 */
export type IssueListResponse = Omit<
  components['schemas']['IssueListResponse'],
  'issues' | 'next_page_token'
> & {
  /** Array of issues for the current page */
  issues: Issue[];
  /** Token for fetching next page (null if no more pages) */
  next_page_token: string | null;
  /** Session holding the pre-edit undo point for a committed create (#4654). */
  undo_session_id?: number | null;
  /** Snapshot that reverses a committed create through the undo API (#4654). */
  undo_snapshot_id?: number | null;
};

export type Dependency = components['schemas']['DependencyResponse']

export type ThreadDependenciesResponse = components['schemas']['ThreadDependenciesResponse']

export type ConnectedThreadInfo = components['schemas']['ConnectedThreadInfo']

export type ConnectedDependenciesResponse = components['schemas']['ThreadConnectedResponse']

export type IssueDependencyEdge = components['schemas']['IssueDependencyEdge']

export type IssueDependenciesResponse = components['schemas']['IssueDependenciesResponse']

/**
 * A positioned node for the dependency flowchart
 */
export interface FlowchartNode {
  /** Thread ID (or negative issue ID for issue nodes) */
  id: number;
  /** Thread or issue title */
  title: string;
  /** X position */
  x: number;
  /** Y position */
  y: number;
  /** Whether this thread is blocked */
  isBlocked: boolean;
  /** True for issue-level nodes (smaller, different style) */
  isIssueNode?: boolean;
  /** Which thread this issue belongs to (only for issue nodes) */
  parentThreadId?: number;
}

/**
 * An edge between two nodes in the dependency flowchart
 */
export interface FlowchartEdge {
  /** Unique edge identifier */
  id: string;
  /** Source node ID */
  sourceId: number;
  /** Target node ID */
  targetId: number;
  /** SVG path data */
  path: string;
  /** Whether this edge represents a blocking relationship */
  isBlocking: boolean;
  /** Whether this edge was synthesized from issue-level dependencies */
  isIssueLevel?: boolean;
}

/**
 * Dependency shape used by the flowchart layout engine.
 * Thread-level deps use this directly; issue-level deps are converted to this
 * form with negative IDs to distinguish from thread IDs.
 */
export interface FlowchartDependency {
  id: number | string;
  source_id: number;
  target_id: number;
  /** True when this edge was synthesized from issue-level dependencies */
  is_issue_level?: boolean;
  /** Parent thread ID for issue-level source (set when source_id is negative) */
  source_parent_thread_id?: number;
  /** Parent thread ID for issue-level target (set when target_id is negative) */
  target_parent_thread_id?: number;
  created_at: string;
}

/**
 * Result of laying out a dependency graph
 */
export interface GraphLayout {
  /** Positioned nodes */
  nodes: FlowchartNode[];
  /** Edges with computed paths */
  edges: FlowchartEdge[];
  /** Total width of the layout */
  width: number;
  /** Total height of the layout */
  height: number;
}

/**
 * Response data from the dice roll endpoint
 */
export interface RollResponse {
  /** ID of the selected thread */
  thread_id: number;
  /** Title of the selected thread */
  title: string;
  /** Number of issues remaining to read in the thread */
  issues_remaining: number;
  /** Position in the reading queue */
  queue_position: number;
  /** Size of the die rolled (e.g., 20 for d20) */
  die_size: number;
  /** Result of the dice roll */
  result: number;
  /** Offset applied to the roll result */
  offset: number;
  /** Number of threads that were snoozed */
  snoozed_count: number;
  /** ID of the selected issue (null if no issues) */
  issue_id: number | null;
  /** Issue number of the selected issue */
  issue_number: string | null;
  /** ID of the next issue after the selected one */
  next_issue_id: number | null;
  /** Issue number of the next issue */
  next_issue_number: string | null;
  /** Total number of issues in the thread */
  total_issues: number | null;
  /** Reading progress percentage */
  reading_progress: string | null;
  /** Concise, reader-facing reason for this roll selection (null when none) */
  explanation?: string | null;
  /** Last rolled result for active thread context (when present) */
  last_rolled_result?: number | null;
}

/**
 * Response from atomically correcting the current issue in an active thread
 */
export interface SetCurrentIssueResponse {
  thread_id: number;
  title: string;
  issues_remaining: number;
  queue_position: number;
  issue_id: number | null;
  issue_number: string | null;
  next_issue_id: number | null;
  next_issue_number: string | null;
  total_issues: number | null;
  reading_progress: string | null;
}

export type BugReportResponse = components['schemas']['BugReportResponse']

/**
 * Reader-context response from GET /v2/issues/{issue_id}/reader-context
 * As defined in issue #1401
 */
export interface ReaderContextResponse {
  issue_id: number
  series: ReaderContextSeries
  crossovers: ReaderContextCrossover[]
  local_chain: ReaderContextLocalChain
}

/**
 * Series information in reader-context response
 */
export interface ReaderContextSeries {
  identity_source: 'comicvine' | 'unavailable'
  canonical_series_id: string | null
  series_name: string | null
  average_rating: number | null
  ratings_count: number
  previous_issue: ReaderContextPreviousIssue | null
  recent_ratings: ReaderContextRecentRating[]  // max 5
  highest_rating: number | null
  lowest_rating: number | null
}

/**
 * Previous issue information in series
 */
export interface ReaderContextPreviousIssue {
  issue_id: number
  issue_number: string
  rating: number | null
}

/**
 * Recent rating information in series
 */
export interface ReaderContextRecentRating {
  issue_id: number
  issue_number: string
  rating: number
}

/**
 * Crossover information in reader-context response
 */
export interface ReaderContextNextMember {
  issue_id: number
  issue_number: string
}

export interface ReaderContextCrossover {
  id: number
  name: string
  applies_to_current_issue: boolean
  membership_kind: 'issue' | 'thread'
  next_member: ReaderContextNextMember | null
  average_rating: number | null
  ratings_count: number
  read_count: number
}

/**
 * Local chain information in reader-context response
 */
export interface ReaderContextLocalChain {
  issues: ReaderContextLocalIssue[]  // max 5
  edges: ReaderContextEdge[]         // max 20
}

/**
 * Local issue information in local_chain
 */
export interface ReaderContextLocalIssue {
  issue_id: number
  issue_number: string
  position: number
  status: string
  relation: 'previous' | 'current' | 'next' | 'future'
  rating: number | null
  crossover_memberships: ReaderContextCrossoverMembership[]  // exact crossover memberships for this issue
}

/**
 * Crossover membership for a local issue
 */
export interface ReaderContextCrossoverMembership {
  id: number
  name: string
}

/**
 * Edge information in local_chain (one-hop dependency/continuity edges)
 */
export interface ReaderContextEdge {
  id: number
  kind: 'dependency' | 'continuity'
  source_issue_id: number
  target_issue_id: number
  source_thread_id: number | null
  target_thread_id: number | null
  source_label: string | null
  target_label: string | null
  /** Owned read status of the source endpoint ("read"/"unread"), when resolvable */
  source_status?: string | null
  /** Owned read status of the target endpoint ("read"/"unread"), when resolvable */
  target_status?: string | null
  note: string | null
  explanation: string | null
}

/**
 * Creator comparison types (issue #3091)
 */
export interface CreatorComparisonRoleStat {
  role: string
  issue_count: number
  rated_issue_count: number
  average_rating: number | null
}

export interface CreatorComparisonSeriesAggregate {
  thread_id: number
  thread_title: string
  issue_count: number
  rated_issue_count: number
  average_rating: number
}

export interface CreatorComparisonIssueRef {
  issue_id: number
  thread_id: number
  thread_title: string
  issue_number: string
  status: string
}

export interface CreatorComparisonItem {
  canonical_creator_key: string
  display_name: string
  normalized_roles: string[]
  average_rating: number | null
  median_rating: number | null
  ratings_count: number
  rating_distribution: Record<string, number>
  top_rating_rate: number | null
  role_stats: CreatorComparisonRoleStat[]
  strongest_series: CreatorComparisonSeriesAggregate[]
  min_rated_issues_per_series: number
  unread_upcoming_count: number
  read_unrated_count: number
  unread_issue_refs: CreatorComparisonIssueRef[]
  read_unrated_issue_refs: CreatorComparisonIssueRef[]
  max_issue_refs_per_group: number
  insufficient_data: boolean
}

export interface CreatorComparisonCoverage {
  rated_issues_total: number
  rated_issues_with_creator_metadata: number
  ratings_complete: boolean
  read_unrated_issues_total: number
  read_unrated_issues_with_creator_metadata: number
  read_unrated_complete: boolean
  unread_issues_total: number
  unread_issues_with_creator_metadata: number
  upcoming_complete: boolean
}

export interface CreatorComparisonResponse {
  comparisons: Record<string, CreatorComparisonItem>
  coverage: CreatorComparisonCoverage
  insufficient_data_keys: string[]
}

/**
 * Creator team-chemistry types (issue #3094)
 *
 * All metrics are descriptive personal-reading data; the API carries baseline
 * context next to every shared average so the UI never implies causation or
 * statistical significance.
 */
export interface CreatorTeamCoverage {
  rated_issues_total: number
  rated_issues_with_creator_metadata: number
  ratings_complete: boolean
}

export interface CreatorTeamMember {
  canonical_creator_key: string
  display_name: string
  roles: string[]
  baseline_rated_count: number
  baseline_average_rating: number | null
  difference_from_baseline: number | null
}

export interface CreatorTeamIssueRef {
  issue_id: number
  thread_id: number
  thread_title: string
  issue_number: string
  effective_rating: number | null
  status: string
}

export interface CreatorTeamSeriesRef {
  thread_id: number
  thread_title: string
  shared_issue_count: number
}

export interface CreatorTeamPair {
  pair_key: string
  creators: CreatorTeamMember[]
  shared_rated_issue_count: number
  shared_average_rating: number | null
  shared_median_rating: number | null
  shared_rating_distribution: Record<string, number>
  shared_series: CreatorTeamSeriesRef[]
  shared_issue_refs: CreatorTeamIssueRef[]
  max_shared_issue_refs: number
}

export interface CreatorTeamChemistryResponse {
  pairs: CreatorTeamPair[]
  pairs_total: number
  min_shared_team_sample: number
  max_ranked_pairs: number
  coverage: CreatorTeamCoverage | null
}

/**
 * Explainable personal taste-discovery types (issue #3093)
 *
 * Every view is deterministic personal analytics derived from the user's own
 * latest effective ratings and confirmed creator credits. Each entry carries
 * the supporting metrics plus the exact rules that qualified it, so the UI can
 * always explain why a creator appeared. Nothing here implies causal or
 * statistically significant effects.
 */
export type CreatorDiscoveryMode =
  | 'consistently_loved'
  | 'polarizing'
  | 'most_read'
  | 'highest_top_rating_rate'
  | 'great_average_small_sample'
  | 'loved_with_unread'
  | 'moved_over_time'

/** One deterministic rule that qualified a creator, with its observed value. */
export interface CreatorDiscoveryReason {
  metric: string
  label: string
  value: number
  threshold: number
  comparison: 'gte' | 'lte' | 'gt' | 'lt'
}

/** One canonical creator inside a discovery view with supporting metrics. */
export interface CreatorDiscoveryEntry {
  canonical_creator_key: string
  display_name: string
  normalized_roles: string[]
  rated_issue_count: number
  average_rating: number | null
  median_rating: number | null
  rating_stddev: number | null
  rating_spread: number | null
  min_rating: number | null
  max_rating: number | null
  top_rating_rate: number | null
  top_rating_count: number
  unread_issue_count: number
  read_unrated_issue_count: number
  trend_direction: string | null
  earlier_average_rating: number | null
  recent_average_rating: number | null
  trend_delta: number | null
  trend_sample_count: number
  reasons: CreatorDiscoveryReason[]
}

/** One bounded discovery view and its qualifying creators. */
export interface CreatorDiscoveryView {
  mode: CreatorDiscoveryMode
  title: string
  description: string
  min_sample: number
  total: number
  truncated: boolean
  max_entries: number
  entries: CreatorDiscoveryEntry[]
}

/** Explicit metadata-coverage state for the discovery aggregation. */
export interface CreatorDiscoveryCoverage {
  rated_issues_total: number
  rated_issues_with_creator_metadata: number
  ratings_complete: boolean
}

/** Response body for the bounded personal taste-discovery endpoint. */
export interface CreatorDiscoveryResponse {
  views: CreatorDiscoveryView[]
  coverage: CreatorDiscoveryCoverage
  minimum_reliable_sample: number
  max_entries_per_view: number
}

/**
 * Creator metric drilldown types (issue #3176)
 */
export interface CreatorMetricCalculation {
  formula: string
  numerator: string
  denominator: string | null
  percentage: string | null
}

export interface CreatorMetricIssue {
  issue_id: number
  thread_id: number
  thread_title: string
  issue_number: string
  status: string
  effective_rating: number | null
  effective_rating_source: string | null
  effective_rating_timestamp: string | null
  creator_roles: string[]
  exclusion_reason: string | null
  missing_rating_cause?: string | null
}

export interface CreatorMetricDrilldown {
  metric_type: string
  creator_key: string
  calculation: CreatorMetricCalculation
  total_count: number
  included_issues: CreatorMetricIssue[]
  excluded_issues: CreatorMetricIssue[]
  pagination: {
    page: number
    page_size: number
    next_page_token: number | string | null
    total_pages: number
  }
}

export interface CreatorRatingDistributionDrilldown extends CreatorMetricDrilldown {
  rating_value: string
  bucket_count: number
  bucket_percentage: number
}

export interface CreatorRoleDrilldown extends CreatorMetricDrilldown {
  role: string
  role_issue_count: number
  role_rated_issue_count: number
  role_average_rating: number | null
}

export interface CreatorSeriesDrilldown extends CreatorMetricDrilldown {
  series_id: number
  series_title: string
  series_issue_count: number
  series_rated_issue_count: number
  series_average_rating: number | null
}

// Issue duplicate reconciliation (#4653)
export interface DuplicateRatingEvent {
  event_id: number
  rating: number
  timestamp: string
}

export interface DuplicateReadEvent {
  event_id: number
  timestamp: string
  issue_number: string | null
  is_synthetic: boolean
}

export interface DuplicateListMembership {
  list_id: number
  list_name: string
  position: number
  entry_id: number
}

export interface DuplicateIssueEvidence {
  issue_id: number
  thread_id: number
  thread_title: string
  issue_number: string
  status: string
  read_at: string | null
  created_at: string
  merged_into_issue_id: number | null
  comicvine_issue_id: string | null
  comicvine_volume_id: number | null
  comicvine_issue_number: string | null
  comicvine_story_number: string | null
  rating_events: DuplicateRatingEvent[]
  read_events: DuplicateReadEvent[]
  list_memberships: DuplicateListMembership[]
  is_synthetic_placeholder_read: boolean
}

export interface DuplicateCandidateGroup {
  group_key: string
  confidence: string
  reason: string
  evidence: DuplicateIssueEvidence[]
  suggested_canonical_issue_id: number | null
  suggested_duplicate_issue_ids: number[]
}

export interface DuplicateDetectionResponse {
  groups: DuplicateCandidateGroup[]
}

export interface ReconcilePreviewAction {
  kind: string
  description: string
  safe: boolean
  requires_decision: boolean
  decision_key: string | null
}

export interface ReconcilePreviewRequest {
  canonical_issue_id: number
  duplicate_issue_ids: number[]
  decisions?: Record<string, string>
}

export interface ReconcilePreviewResponse {
  canonical_issue_id: number
  duplicate_issue_ids: number[]
  canonical: DuplicateIssueEvidence
  duplicates: DuplicateIssueEvidence[]
  actions: ReconcilePreviewAction[]
  warnings: string[]
  can_apply: boolean
  preview_token: string
}

export interface ReconcileApplyRequest {
  canonical_issue_id: number
  duplicate_issue_ids: number[]
  decisions?: Record<string, string>
  preview_token: string
}

export interface ReconcileApplyResponse {
  canonical_issue_id: number
  merged_issue_ids: number[]
  moved_event_ids: number[]
  moved_mapping_ids: number[]
  moved_list_entry_ids: number[]
  suppressed_duplicate_issue_ids: number[]
  undo_snapshot_id: number | null
  warnings: string[]
}

export interface ReconcileUndoRequest {
  reconciliation_id: number
}

export interface ReconcileUndoResponse {
  reconciliation_id: number
  undone: boolean
  warnings: string[]
}
