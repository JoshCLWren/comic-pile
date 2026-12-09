import { displayReadingListName } from '../utils/cblSourceDisplay'
import { defaultHttpClient, type HttpClient } from './httpClient'

export type ContinuityPlanNodeType = 'issue' | 'crossover' | 'thread'

export type ContinuityPlanOrderingMode = 'strict_sequential' | 'informational'

/** Reader-facing label for a plan's ordering mode. */
export function readingPlanModeLabel(
  mode: ContinuityPlanOrderingMode | string,
): 'Strict' | 'Informational' {
  return mode === 'strict_sequential' ? 'Strict' : 'Informational'
}

export type ContinuityPlanInferredGateKind = 'thread_entry' | 'reading_order'

export interface ExplicitReaderOrderMigrationContract {
  kind: 'explicit_reader_order'
  classification_family_keys: string[]
  selected_dependency_ids: number[]
  issue_ids: number[]
  edges: Array<[number, number]>
  issue_fingerprint: string
  edge_fingerprint: string
}

export interface ContinuityPlanLane {
  id: string
  name: string
  order: number
  inferred_gate_kind?: ContinuityPlanInferredGateKind | null
  migration_contract?: ExplicitReaderOrderMigrationContract | null
}

export interface ConvergenceGateTarget {
  node_type: ContinuityPlanNodeType
  node_id: string
}

export interface ContinuityPlanNode {
  id: string
  node_type: ContinuityPlanNodeType
  ref_id: number
  lane_id: string
  position: number
  label?: string | null
  is_checkpoint?: boolean
  checkpoint_target_ref_id?: number | null
  checkpoint_target_ref_ids?: number[]
  convergence_gate?: ConvergenceGateTarget[]
  source_paths?: string[] | null
  source_cbl_placements?: Array<{ source_path: string; position: number }> | null
  source_role?: 'core' | 'context/prelude' | 'epilogue' | 'unknown' | null
  source_confidence?: 'high' | 'medium' | 'low' | null
  source_explanation?: string | null
  source_story_arc_ids?: string[] | null
  source_target_story_arc_id?: string | null
  reader_role?: 'required/core' | 'recommended' | 'optional' | 'context/prelude' | 'aftermath/epilogue' | 'skipped/excluded' | null
  reader_optional?: boolean | null
}

export interface ContinuityPlanWrite {
  name: string
  ordering_mode: ContinuityPlanOrderingMode
  lanes: ContinuityPlanLane[]
  nodes: ContinuityPlanNode[]
  expected_updated_at?: string | null
}

export interface ContinuityPlan extends ContinuityPlanWrite {
  id: number
  user_id: number
  created_at: string
  updated_at: string
}

export interface ContinuityPlanListItem {
  id: number
  name: string
  ordering_mode: ContinuityPlanOrderingMode
  lane_count: number
  step_count: number
  source_paths: string[]
  source_names?: Record<string, string>
  updated_at: string
}

export type ReadingPlanIssueAvailability = 'read' | 'available' | 'blocked' | 'later' | 'excluded' | 'inactive'

export interface ReadingPlanBlocker {
  issue_id: number
  thread_id: number
  thread_title: string
  issue_number: string
  explanation: string
}

export interface ReadingPlanReaderIssue {
  occurrence_id: string
  issue_id: number
  lane_id: string
  display_position: number
  label?: string | null
  reader_role?: string | null
  reader_optional?: boolean | null
  is_checkpoint?: boolean
  checkpoint_target_ref_id?: number | null
  checkpoint_target_ref_ids?: number[]
  issue_number: string
  thread_id: number
  thread_title: string
  status: string
  availability: ReadingPlanIssueAvailability
  blockers: ReadingPlanBlocker[]
  source_paths: string[]
}

export interface ReadingPlanReaderLane {
  id: string
  name: string
  order: number
  issues: ReadingPlanReaderIssue[]
}

export interface ReadingPlanSourceSnapshot {
  id: number
  raw_source_path: string
  display_name?: string | null
  repository: string | null
  source_path: string | null
  revision_sha: string | null
  content_hash: string | null
  adopted_at: string | null
  recorded_at: string
}

export interface ReadingPlanReleaseSourceStatus {
  source_id: number
  thread_id: number
  external_identity_id: number
  provider_volume_id: string
  provider_title: string | null
  provider_publisher: string | null
  provider_start_year: number | null
  provider_issue_count: number | null
  enabled: boolean
  last_synced_at: string | null
}

/** How a plan thread's ComicVine series mapping currently stands. */
export type ReadingPlanReleaseMappingState = 'confirmed' | 'ambiguous' | 'unmapped'

/**
 * One ComicVine volume a reader may follow for a plan thread.
 *
 * `enableable` is true only for a confirmed series mapping that is not already
 * followed. Ambiguous and unmapped threads carry no usable volume yet and are
 * routed to mapping repair instead.
 */
export interface ReadingPlanReleaseCandidate {
  thread_id: number
  thread_title: string
  mapping_state: ReadingPlanReleaseMappingState
  external_identity_id: number | null
  provider_volume_id: string | null
  provider_title: string | null
  provider_publisher: string | null
  provider_start_year: number | null
  provider_issue_count: number | null
  mapping_status: string | null
  enableable: boolean
  followed: boolean
}

/** A followed ComicVine volume and its provider display metadata. */
export interface ReadingPlanReleaseSource {
  id: number
  plan_id: number
  custom_cbl_list_id: number | null
  thread_id: number
  external_identity_id: number
  provider: string
  provider_volume_id: string
  provider_title: string | null
  enabled: boolean
  last_synced_at: string | null
  created_at: string
  updated_at: string
}

/** Payload that subscribes a plan thread to a confirmed ComicVine volume. */
export interface ReleaseSourceCreateRequest {
  plan_id: number
  thread_id: number
  external_identity_id: number
  custom_cbl_list_id?: number | null
}

export interface ReadingPlanReaderView {
  reading_list_id: number | null
  plan_id: number
  name: string
  ordering_mode: ContinuityPlanOrderingMode
  progress: { total_issues: number; read_issues: number }
  available_now: ReadingPlanReaderIssue[]
  blocked_next: ReadingPlanReaderIssue[]
  lanes: ReadingPlanReaderLane[]
  sources: ReadingPlanSourceSnapshot[]
  release_sources: ReadingPlanReleaseSourceStatus[]
  release_candidates: ReadingPlanReleaseCandidate[]
}

/** The source the reader resolved against an owned list (the only kind carrying a display name). */
export function authoritativeReadingListSource(
  view: Pick<ReadingPlanReaderView, 'sources'>,
): ReadingPlanSourceSnapshot | undefined {
  return view.sources.find((source) => source.display_name != null)
}

/**
 * The single authoritative Reading List this Plan follows, when owner-resolved.
 *
 * The reader sets `reading_list_id` only after joining the Plan's source FK to
 * exactly one list owned by the reader, and that source row is the only kind
 * carrying `display_name`. The raw source path is never parsed for the id: a
 * linked row may keep its original CBL path (or a non-numeric suffix) while
 * its FK is the authority, so re-deriving the id from the path string makes a
 * correctly relinked Plan look unresolved.
 */
export function resolvedOwnedReadingListId(
  view: Pick<ReadingPlanReaderView, 'reading_list_id' | 'sources'>,
): number | null {
  const id = view.reading_list_id
  if (id == null || !Number.isSafeInteger(id) || id <= 0) return null
  // If there's a source with the same id, consider it authoritative
  const sourceWithId = view.sources.find((source) => source.id === id)
  if (sourceWithId) {
    return id
  }
  // Otherwise, require an authoritative source (display_name != null)
  return authoritativeReadingListSource(view) ? id : null
}

/** Display names by raw source path, with the reader's canonical `custom-cbl:<id>` issue path aliased to the authoritative list name. */
export function readingPlanSourceNames(
  view: Pick<ReadingPlanReaderView, 'reading_list_id' | 'sources'>,
): Record<string, string> {
  const names = Object.fromEntries(
    view.sources.map((source) => [
      source.raw_source_path,
      displayReadingListName(source.display_name, source.source_path ?? source.raw_source_path) ??
        'Reading order',
    ]),
  )
  const listId = resolvedOwnedReadingListId(view)
  const authoritative = listId != null ? authoritativeReadingListSource(view) : undefined
  if (listId != null && authoritative) {
    names[`custom-cbl:${listId}`] =
      displayReadingListName(
        authoritative.display_name,
        authoritative.source_path ?? authoritative.raw_source_path,
      ) ?? 'Reading order'
  }
  return names
}


export interface SyncRequest {
  as_of: string
  refresh?: boolean
}

export interface SourceSyncFailure {
  source_id: number
  plan_id: number
  thread_id: number
  volume_id: number
  error: string
}

export interface SyncReport {
  total_sources: number
  enabled_sources: number
  checked_sources: number
  successful_sources: number
  failed_sources: number
  issues_checked: number
  created_issues: number
  reused_issues: number
  future_skips: number
  unknown_date_skips: number
  conflicts: number
  issue_failures: number
  excluded_sources: number
  excluded_issues: number
  skipped_sources: number
  failures: SourceSyncFailure[]
}

export interface SyncResponse {
  success: boolean
  message: string
  result: SyncReport
}

export interface SyncStatusSource {
  id: number
  reading_plan_id: number
  thread_id: number
  external_identity_id: number
  provider_volume_id: string
  enabled: boolean
  last_synced_at: string | null
}

export interface SyncStatusResponse {
  total_sources: number
  enabled_sources: number
  sources: SyncStatusSource[]
}

export interface ReleaseSourceUpdateRequest {
  enabled: boolean
}

/**
 * Build the continuity-plan service bound to an HTTP client.
 *
 * @param client - HTTP transport used for every continuity-plan request.
 * @returns The continuity plans API bound to `client`.
 */
export function createContinuityPlansApi(client: HttpClient) {
  return {
    list: (): Promise<ContinuityPlanListItem[]> =>
      client.get<ContinuityPlanListItem[]>('/v2/continuity-plans/'),
    create: (payload: ContinuityPlanWrite) =>
      client.post<ContinuityPlan, ContinuityPlanWrite>('/v2/continuity-plans/', payload),
    get: (planId: number) =>
      client.get<ContinuityPlan>(`/v2/continuity-plans/${planId}`),
    getReader: (planId: number) =>
      client.get<ReadingPlanReaderView>(`/v2/continuity-plans/${planId}/reader`),
    listReleaseSources: (planId: number) =>
      client.get<ReadingPlanReleaseSourceStatus[]>(
        `/v2/continuity-plans/${planId}/release-sources/reader`,
      ),
    createReleaseSource: (payload: ReleaseSourceCreateRequest) =>
      client.post<ReadingPlanReleaseSource, ReleaseSourceCreateRequest>(
        '/v2/continuity-plans/release-sources/',
        payload,
      ),
    updateReleaseSource: (sourceId: number, payload: ReleaseSourceUpdateRequest) =>
      client.patch<ReadingPlanReleaseSourceStatus>(
        `/v2/continuity-plans/release-sources/${sourceId}`,
        payload,
      ),
    updateReleaseSourceEnabled: (sourceId: number, enabled: boolean) =>
      client.patch<ReadingPlanReleaseSourceStatus>(
        `/v2/continuity-plans/release-sources/${sourceId}`,
        { enabled },
      ),
    getSyncStatus: () =>
      client.get<SyncStatusResponse>('/v2/reading-plan-sync/status'),
    syncReleaseSources: (payload: SyncRequest) =>
      client.post<SyncResponse>('/v2/reading-plan-sync/runs', payload),
    update: (planId: number, payload: ContinuityPlanWrite) =>
      client.put<ContinuityPlan, ContinuityPlanWrite>(`/v2/continuity-plans/${planId}`, payload),
    delete: (planId: number) =>
      client.delete<void>(`/v2/continuity-plans/${planId}`),
  }
}

export const continuityPlansApi = createContinuityPlansApi(defaultHttpClient())
