/**
 * Owner contract types for the synthetic issue #4657 recovery journey fixtures.
 *
 * Every type here describes one synthetic payload or request shape the
 * recovery fixtures install and assert against; it carries no implementation
 * and never widens into an open dictionary, so callers keep concrete value
 * contracts at the boundary.
 */

/** One eligible Roll face the pool can map to a die result. */
export interface RollFace {
  threadId: number
  threadTitle: string
  issueId: number
  issueNumber: string
}

/** One synthetic issue-card projection served by the batched cards read. */
export interface RecoveryIssueCard {
  issue_id: number
  thread_id: number
  thread_title: string
  issue_number: string
  status: 'read' | 'unread'
  rating: number | null
  mapping_state: string
  has_confirmed_identity: boolean
  issue_number_alias: string | null
  provider_issue_number: string | null
  comicvine_issue_id: number | null
  cover_image_url: string | null
}

/** One issue a recovery boundary waits on, with its reading-list context. */
export interface RecoveryBoundaryIssue {
  issue_id: number
  issue_number: string
  label: string
  reading_lists: Array<{ list_id: number; mode: string; name: string }>
  thread_id: number
  thread_title: string
  volume_label: string | null
}

/** The recovery editor slot a boundary offers; synthetic fixtures stay null. */
export interface RecoveryBoundaryEditor {
  issue_id: number
  issue_number: string
}

/** The next actionable target inside a recovery boundary. */
export interface RecoveryBoundaryNext {
  issue: RecoveryBoundaryIssue
  editor: RecoveryBoundaryEditor | null
}

/** Blocker kinds a recovery boundary can carry. */
export interface RecoveryBoundaryBlocker {
  kind: string
  origin: string
  reason: string
  waiting_on: RecoveryBoundaryIssue[]
  editor: RecoveryBoundaryEditor | null
}

/** A blocked or available recovery boundary for one thread. */
export interface RecoveryBoundary {
  thread_id: number
  state: 'blocked' | 'available'
  summary: string
  next: RecoveryBoundaryNext | null
  blockers: RecoveryBoundaryBlocker[]
}

/** One ordering edge participating in a stored reading-order cycle. */
export interface RecoveryGraphCycleEdge {
  kind: string
  origin: string
  list_id: number | null
  list_name: string
  prerequisite_id: number | null
  source: RecoveryGraphCycleEndpoint
  target: RecoveryGraphCycleEndpoint
}

/** One endpoint (issue) of a stored ordering edge. */
export interface RecoveryGraphCycleEndpoint {
  issue_id: number
  issue_number: string
  series_title: string
  thread_id: number
}

/** One stored ordering cycle reported by the reading graph. */
export interface RecoveryGraphCycle {
  message: string
  edges: RecoveryGraphCycleEdge[]
}

/** One stored ordering rule a repair can remove. */
export interface RecoveryGraphRepair {
  action: string
  label: string
  detail: string
  list_id: number
  issue_id: number | null
  prerequisite_id: number | null
}

/** One list or thread a stored ordering repair affects. */
export interface RecoveryGraphAffected {
  list_id?: number | null
  thread_id?: number | null
}

/** Reading-graph status response for one recovery journey. */
export interface RecoveryGraph {
  status: string
  cycles: RecoveryGraphCycle[]
  cyclic_issue_ids: number[]
  repairs: RecoveryGraphRepair[]
  affected_lists: RecoveryGraphAffected[]
  affected_threads: RecoveryGraphAffected[]
  unresolved_reference_count: number
}

/** ComicVine volume offered by the synthetic series search stub. */
export interface RecoveryComicvineVolume {
  comicvine_volume_id: number
  name: string
  publisher: string
  start_year: number
  issue_count: number
  site_detail_url: string | null
  image: string | null
}

/** One ComicVine issue candidate offered for the selected volume. */
export interface RecoveryComicvineIssue {
  comicvine_issue_id: number
  issue_number: string
  name: string
  cover_date: string | null
  store_date: string | null
  image_url: string | null
  site_detail_url: string | null
}

/** Series-mapping preview row classification and reviewed-commit stance. */
export interface RecoveryMappingPreviewRow {
  row_id: string
  issue_id: number
  issue_number: string
  title: string
  classification: string
  thread_id: number
  thread_title: string
  current_mapping_status: string
  proposed_mapping: boolean
  default_selected: boolean
  metadata_refresh_required: boolean
  reason: string | null
}

/** Series-mapping preview response for the Queue Match series dialog. */
export interface RecoveryMappingPreview {
  preview_token: string | null
  scope: {
    status: string
    scope_key: string
    origin_issue_id: number
    series_label: string
    basis: string | null
  }
  provider_series: {
    id: string
    name: string
    publisher: string
    start_year: number
    count_of_issues: number
    site_detail_url: string | null
    image: string | null
  }
  counts: {
    already_confirmed: number
    safe_exact_match: number
    needs_review_ambiguous: number
    needs_review_conflict: number
    unresolved: number
    excluded_special: number
  }
  rows: RecoveryMappingPreviewRow[]
  issued_at: number
  expires_at: number | null
}

/** Synthetic recovery request body parsed at the route boundary. */
export interface RecoveryJourneyRequestBody {
  readonly confirm?: boolean
  readonly approved_row_ids?: readonly string[]
  readonly issue_ids?: readonly number[]
  readonly thread_ids?: readonly number[]
}

/** One persisted bulk read operation discoverable from History. */
export interface RecoveryBulkOperation {
  threadId: number
  operation: RecoveryBulkOperationRecord
}

export interface RecoveryBulkOperationRecord {
  id: number
  undone_at: string | null
}

/** Series-mapping commit outcome for one reviewed preview. */
export interface RecoverySeriesMappingCommitResponse {
  idempotency_key: string
  confirmed_issue_ids: number[]
  already_confirmed_issue_ids: number[]
  needs_review_issue_ids: number[]
  hydration_queued_issue_ids: number[]
  series_mapping: {
    provider: string
    external_id: string
    status: string
    evidence_source: string
  }
}
