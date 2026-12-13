import { defaultHttpClient, type HttpClient } from './httpClient'

/**
 * Canonical stop-reading contracts behind the unified Stop reading /
 * Abandon actions (#6746).
 *
 * Series stops use the #6744 transactional endpoint
 * (`queue-exclusions:stopReadingSeries` / `:resumeReadingSeries`); Reading
 * List and downstream-branch abandonments use the #6745 endpoints under
 * `/v2/reading-lists/{listId}/abandonments`. This module owns no second
 * backend contract: it only names the wire shapes those canonical
 * operations already publish, and the client never computes scope itself.
 */

/** One exact publishing series stopped through the #6744 operation. */
export interface StopReadingSeriesResponse {
  thread_id: number
  /** Effective durable scope the server resolved: `volume` or `thread`. */
  scope: string
  provider?: string
  external_volume_id?: string
  collection_exclusion_id: number
  already_stopped: boolean
  affected_thread_ids: number[]
  excluded_thread_ids: number[]
  /** Unread issues abandoned by this call. */
  abandoned_issue_ids: number[]
  affected_list_ids: number[]
  newly_skipped_entry_count: number
  bypassed_prerequisite_ids: number[]
}

/** One exact publishing series resumed through the #6744 operation. */
export interface ResumeReadingSeriesResponse {
  thread_id: number
  removed_scopes: string[]
  provider?: string
  external_volume_id?: string
  volume_exclusion_retained: boolean
  restored_thread_ids: number[]
  list_skips_preserved: boolean
}

/** Intent for one Reading List abandonment (#6745). */
export type ReadingAbandonmentMode = 'whole_list' | 'branch'

export interface ReadingAbandonmentRequest {
  mode: ReadingAbandonmentMode
  /** Required for `branch`: the active list entry where abandonment starts. */
  anchor_issue_id?: number
  /** Optimistic token from the exact server preview; commit re-verifies it. */
  expected_scope_hash?: string
}

export interface ReadingAbandonmentAffectedList {
  id: number
  name: string
  is_source: boolean
  shared_issue_count: number
}

export interface ReadingAbandonmentPreview {
  list_id: number
  list_name: string
  mode: string
  anchor_issue_id: number | null
  scope_hash: string
  affected_series_count: number
  unread_issue_count: number
  whole_series_count: number
  issue_scoped_count: number
  protected_series_count: number
  protected_issue_count: number
  affected_personal_lists: ReadingAbandonmentAffectedList[]
}

export interface ReadingAbandonmentOperation {
  id: number
  list_id: number
  mode: string
  anchor_issue_id: number | null
  status: string
  scope_hash: string
  queue_exclusion_group_id: number | null
  created_at: string
  restored_at: string | null
  /** True when a retry found the durable result instead of writing again. */
  idempotent: boolean
  excluded_thread_ids: number[]
  excluded_issue_ids: number[]
  skipped_entry_ids: number[]
}

/**
 * Build the unified stop-reading service bound to an HTTP client.
 *
 * Preview, commit and restore are the canonical transactional operations
 * behind the unified Stop reading / Abandon actions. Series stops have no
 * preview endpoint in #6744, so the client confirms from the named title
 * and reports the server's committed counts; list and branch abandonments
 * are previewed by #6745 before commit, and commit re-derives and verifies
 * that exact scope under the reader lock.
 */
export function createReadingAbandonmentsApi(client: HttpClient) {
  return {
    stopReadingSeries: (threadId: number) =>
      client.post<StopReadingSeriesResponse, { thread_id: number }>(
        '/v2/queue-exclusions:stopReadingSeries',
        { thread_id: threadId },
      ),
    resumeReadingSeries: (threadId: number) =>
      client.post<ResumeReadingSeriesResponse, { thread_id: number }>(
        '/v2/queue-exclusions:resumeReadingSeries',
        { thread_id: threadId },
      ),
    previewAbandonment: (listId: number, request: ReadingAbandonmentRequest) =>
      client.post<ReadingAbandonmentPreview, ReadingAbandonmentRequest>(
        `/v2/reading-lists/${listId}/abandonment-previews`,
        request,
      ),
    commitAbandonment: (listId: number, request: ReadingAbandonmentRequest) =>
      client.post<ReadingAbandonmentOperation, ReadingAbandonmentRequest>(
        `/v2/reading-lists/${listId}/abandonments`,
        request,
      ),
    restoreAbandonment: (listId: number, operationId: number) =>
      client.delete<ReadingAbandonmentOperation>(
        `/v2/reading-lists/${listId}/abandonments/${operationId}`,
      ),
  }
}

export const readingAbandonmentsApi = createReadingAbandonmentsApi(defaultHttpClient())
