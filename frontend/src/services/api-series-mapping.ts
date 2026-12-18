import type { components } from '../generated/openapi'
import { defaultHttpClient, type HttpClient } from './httpClient'
import { typedOperation } from './typedOperation'

/**
 * Preview classification vocabulary reported by the series-mapping surface.
 *
 * New mappings require `safe_exact_match`. Verified `already_confirmed` rows may
 * also be approved when the server explicitly marks their metadata for refresh.
 */
export type SeriesMappingClassification = components['schemas']['SeriesMappingPreviewResponse']['rows'][number]['classification']

/** The one preview classification that may be bulk-confirmed. */
export const BULK_SAFE_SERIES_MAPPING_CLASSIFICATION = 'safe_exact_match'

export type SeriesMappingPreviewScope = components['schemas']['SeriesMappingPreviewScope']

export type SeriesMappingPreviewCounts = components['schemas']['SeriesMappingPreviewCounts']

export type SeriesMappingPreviewProviderSeries =
  components['schemas']['SeriesMappingPreviewProviderSeries']

export type SeriesMappingPreviewRow = components['schemas']['SeriesMappingPreviewRow']

export type SeriesMappingPreviewResponse = components['schemas']['SeriesMappingPreviewResponse']

export type SeriesMappingPreviewRequest = components['schemas']['SeriesMappingPreviewRequest']

export type SeriesMappingScopeMode =
  components['schemas']['SeriesMappingPreviewRequest']['scope_mode']

export type SeriesMappingCommitRequest = components['schemas']['CommitRequest']

export type SeriesMappingCommitSeriesMapping = components['schemas']['CommitSeriesMapping']

/** A row the server refused to apply, with a safe, actionable reason. */
export type SeriesMappingCommitRefusedRow = components['schemas']['RefusedRow']

/** Cover result for one applied approved row. */
export type SeriesMappingCoverOutcomeStatus = components['schemas']['CoverOutcomeStatus']

export type SeriesMappingCoverOutcome = components['schemas']['CoverOutcome']

export type SeriesMappingCommitResponse = components['schemas']['CommitResponse']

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

/** Explain why no approval can be offered without confusing an outage with a mismatch. */
export function seriesMappingScopeMessage(basis: string | null | undefined): string {
  switch (basis) {
    case 'provider_roster_unavailable':
      return 'ComicVine did not return the issue list for this volume. Try again to check it. Nothing was changed.'
    case 'queue_thread_bootstrap_no_exact_match':
      return 'No issue numbers in this series match this ComicVine volume safely. Choose a different volume or check the individual issues. Nothing was changed.'
    case 'queue_thread_bootstrap_volume_identity_mismatch':
      return 'This ComicVine volume does not match this series. Choose a different volume. Nothing was changed.'
    case 'thread_has_no_issues':
      return 'This series has no tracked issues to map. Nothing was changed.'
    case 'origin_issue_not_found':
    case 'origin_issue_without_thread':
      return 'The issue used to check this series is no longer available. Close this dialog and reopen Map series. Nothing was changed.'
    default:
      return 'ComicPile could not establish a safe mapping scope for this series, so there is no plan to approve. Nothing was changed.'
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
      typedOperation(client, 'post', '/api/v2/seriesMappings:preview', { body: request }),
    commit: (request: SeriesMappingCommitRequest) =>
      typedOperation(client, 'post', '/api/v2/series-mapping-commits', { body: request }),
  }
}

export const seriesMappingApi = createSeriesMappingApi(defaultHttpClient())
