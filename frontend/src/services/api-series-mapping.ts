import { defaultHttpClient, type HttpClient } from './httpClient'

/**
 * Preview classification vocabulary reported by the series-mapping surface.
 *
 * New mappings require `safe_exact_match`. Verified `already_confirmed` rows may
 * also be approved when the server explicitly marks their metadata for refresh.
 */
export type SeriesMappingClassification =
  | 'already_confirmed'
  | 'safe_exact_match'
  | 'needs_review_ambiguous'
  | 'needs_review_conflict'
  | 'unresolved'
  | 'excluded_special'

/** The one preview classification that may be bulk-confirmed. */
export const BULK_SAFE_SERIES_MAPPING_CLASSIFICATION = 'safe_exact_match'

export interface SeriesMappingPreviewScope {
  status: 'available' | 'unavailable'
  scope_key: string | null
  origin_issue_id: number
  series_label: string | null
  basis: string | null
}

export interface SeriesMappingPreviewCounts {
  already_confirmed: number
  safe_exact_match: number
  needs_review_ambiguous: number
  needs_review_conflict: number
  unresolved: number
  excluded_special: number
}

export interface SeriesMappingPreviewProviderSeries {
  id: string
  name: string | null
  publisher: string | null
  start_year: number | null
  count_of_issues: number | null
  site_detail_url: string | null
  image: Record<string, string> | null
}

export interface SeriesMappingPreviewRow {
  row_id: string
  issue_id: number
  issue_number: string
  title: string | null
  classification: SeriesMappingClassification
  thread_id: number | null
  thread_title: string | null
  current_mapping_status: string | null
  proposed_mapping: boolean
  default_selected: boolean
  metadata_refresh_required?: boolean
  reason: string | null
}

export interface SeriesMappingPreviewResponse {
  preview_token: string | null
  scope: SeriesMappingPreviewScope
  provider_series: SeriesMappingPreviewProviderSeries | null
  counts: SeriesMappingPreviewCounts
  rows: SeriesMappingPreviewRow[]
  issued_at: number
  expires_at: number | null
}

export interface SeriesMappingPreviewRequest {
  origin_issue_id: number
  provider: string
  provider_series_external_id: string
  /**
   * Preview scope mode. `confirmed_origin` (default) is the generic contract that needs
   * confirmed origin evidence before offering sibling issues. `queue_thread_bootstrap` is the
   * Queue repair mode that may propose the anchor's whole owned thread, including its first
   * issue, against a matching provider volume.
   */
  scope_mode?: SeriesMappingScopeMode
}

export type SeriesMappingScopeMode = 'confirmed_origin' | 'queue_thread_bootstrap'

export interface SeriesMappingCommitRequest {
  preview_token: string
  idempotency_key: string
  approved_row_ids: string[]
}

export interface SeriesMappingCommitSeriesMapping {
  provider: string
  external_id: string
  status: string
  evidence_source: string
}

/** A row the server refused to apply, with a safe, actionable reason. */
export interface SeriesMappingCommitRefusedRow {
  row_id: string
  issue_id: number | null
  thread_id: number | null
  reason_code: string
  correlation_id: string
}

/** Cover result for one applied approved row. */
export type SeriesMappingCoverOutcomeStatus = 'saved' | 'unchanged' | 'unresolved'

export interface SeriesMappingCoverOutcome {
  row_id: string
  issue_id: number | null
  thread_id: number | null
  status: SeriesMappingCoverOutcomeStatus
  /** Why the confirmed identity still has no cover, when `status` is unresolved. */
  reason_code?: string | null
}

export interface SeriesMappingCommitResponse {
  idempotency_key: string
  confirmed_issue_ids: number[]
  already_confirmed_issue_ids: number[]
  needs_review_issue_ids: number[]
  hydration_queued_issue_ids: number[]
  series_mapping: SeriesMappingCommitSeriesMapping
  /** Present on row-level commit responses; absent on older receipts. */
  refused_rows?: SeriesMappingCommitRefusedRow[]
  /** Per-row cover results; absent on receipts written before #6346. */
  cover_outcomes?: SeriesMappingCoverOutcome[]
}

/**
 * A preview row that reports a locally owned ComicPile issue.
 *
 * Rows without a `thread_id` are provider inventory for the selected volume; they
 * describe issues the reader does not own and can never be bulk-confirmed.
 */
export function isOwnedSeriesMappingRow(row: SeriesMappingPreviewRow): boolean {
  return row.thread_id !== null
}

/**
 * Return the rows a caller may bulk-approve for this preview.
 *
 * Owned exact matches and explicitly flagged metadata refreshes qualify.
 * Provider inventory and other confirmations never reach the commit surface.
 */
export function bulkApprovableSeriesMappingRows(
  rows: SeriesMappingPreviewRow[],
): SeriesMappingPreviewRow[] {
  return rows.filter(
    (row) =>
      (row.classification === BULK_SAFE_SERIES_MAPPING_CLASSIFICATION ||
        (row.classification === 'already_confirmed' && row.metadata_refresh_required === true)) &&
      isOwnedSeriesMappingRow(row),
  )
}

/**
 * The Queue bootstrap scope basis that reports a provider volume whose title
 * disagrees with the owned thread title.
 *
 * A disagreement is evidence to explain rather than a refusal: the preview
 * stays reviewable, but nothing is pre-selected, so a low-confidence automatic
 * result can never be silently confirmed (#6344).
 */
export const SERIES_MAPPING_VOLUME_IDENTITY_MISMATCH_BASIS =
  'queue_thread_bootstrap_volume_identity_mismatch'

/**
 * The reader's explicit per-row choice on a preview surface.
 *
 * Mapped row id to the reader's decision. An absent entry means "the reader
 * has not decided", so the row keeps the `default_selected` the preview
 * reported. This is an override of the preview default rather than a list of
 * rows the reader unchecked, because a preview that ships rows unselected (a
 * mismatched volume, #6546) must still let the reader opt a row in.
 */
export type SeriesMappingRowSelection = ReadonlyMap<string, boolean>

/**
 * Record the reader's decision for one preview row.
 *
 * Both directions are explicit, so checking a row the preview left unselected
 * and re-checking a row the reader previously cleared behave the same way.
 *
 * @param selection - The current explicit decisions.
 * @param rowId - The row being toggled.
 * @param checked - Whether the reader just selected the row.
 * @returns A new selection map; the previous one is never mutated.
 */
export function toggleSeriesMappingRowSelection(
  selection: SeriesMappingRowSelection,
  rowId: string,
  checked: boolean,
): SeriesMappingRowSelection {
  const next = new Map(selection)
  next.set(rowId, checked)
  return next
}

/**
 * Resolve which rows the reader approved, in the order the preview listed them.
 *
 * @param rows - The approvable rows of the current preview.
 * @param selection - The reader's explicit decisions over their defaults.
 * @returns The approved row ids, ready for the commit request.
 */
export function selectedSeriesMappingRowIds(
  rows: readonly SeriesMappingPreviewRow[],
  selection: SeriesMappingRowSelection,
): string[] {
  const approved: string[] = []
  for (const row of rows) {
    if (selection.get(row.row_id) ?? row.default_selected) {
      approved.push(row.row_id)
    }
  }
  return approved
}

/** Default actionable next steps for non-match/partial mapping results. */
export const SERIES_MAPPING_NEXT_STEPS =
  'Search by a different name, paste a ComicVine volume or issue URL, or map the issue manually.'

/** Explain why no approval can be offered without confusing an outage with a mismatch. */
export function seriesMappingScopeMessage(basis: string | null): string {
  switch (basis) {
    case 'provider_roster_unavailable':
      return 'ComicVine did not return the issue list for this volume. Try again to check it. Nothing was changed.'
    case 'queue_thread_bootstrap_no_exact_match':
      return `No issue numbers in this series match this ComicVine volume safely. ${SERIES_MAPPING_NEXT_STEPS}`
    case 'queue_thread_bootstrap_volume_identity_mismatch':
      return `This ComicVine volume does not match this series. ${SERIES_MAPPING_NEXT_STEPS}`
    case 'thread_has_no_issues':
      return 'This series has no tracked issues to map. Nothing was changed.'
    case 'origin_issue_not_found':
    case 'origin_issue_without_thread':
      return 'The issue used to check this series is no longer available. Close this dialog and reopen Map series. Nothing was changed.'
    default:
      return `ComicPile could not establish a safe mapping scope for this series, so there is no plan to approve. ${SERIES_MAPPING_NEXT_STEPS}`
  }
}

/**
 * Build the series-mapping service bound to an HTTP client.
 *
 * @param client - HTTP transport used for every request.
 * @returns The series-mapping service bound to `client`.
 */
export function createSeriesMappingApi(client: HttpClient) {
  return {
    /**
     * Stateless AIP-136 collection custom method (#5716). The retired v1
     * preview URL is not used by any caller; this operation only builds a plan
     * and signs an idempotency token for the durable v2 commit below.
     */
    preview: (request: SeriesMappingPreviewRequest) =>
      client.post<SeriesMappingPreviewResponse>('/v2/seriesMappings:preview', request),
    commit: (request: SeriesMappingCommitRequest) =>
      client.post<SeriesMappingCommitResponse>('/v2/series-mapping-commits', request),
  }
}

export const seriesMappingApi = createSeriesMappingApi(defaultHttpClient())
