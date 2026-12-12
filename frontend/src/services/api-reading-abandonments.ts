import { defaultHttpClient, type HttpClient } from './httpClient'

/** Reader intent for one canonical stop-reading operation (#6746). */
export type ReadingAbandonmentMode = 'series' | 'whole_list' | 'branch'

export interface ReadingAbandonmentScopeRequest {
  mode: ReadingAbandonmentMode
  thread_id?: number
  list_id?: number
  anchor_issue_id?: number
  /** Stop protected (shared) series everywhere too instead of protecting them. */
  include_protected_series?: boolean
}

export interface ReadingAbandonmentSeriesPreview {
  thread_id: number
  title: string
  /** `series` stops the whole publishing series; `issue` stops only listed issues. */
  scope: 'series' | 'issue'
  unread_issue_count: number
  protected: boolean
  shared_list_names: string[]
}

export interface ReadingAbandonmentAffectedList {
  id: number
  name: string
  is_source: boolean
  shared_issue_count: number
}

export interface ReadingAbandonmentPreview {
  mode: ReadingAbandonmentMode
  scope_hash: string
  already_excluded: boolean
  nothing_to_stop: boolean
  series_count: number
  unread_issue_count: number
  protected_series_count: number
  series: ReadingAbandonmentSeriesPreview[]
  affected_lists: ReadingAbandonmentAffectedList[]
}

export interface ReadingAbandonmentCommitRequest extends ReadingAbandonmentScopeRequest {
  scope_hash: string
}

export interface ReadingAbandonmentCommitResponse {
  operation_id: number | null
  already_excluded: boolean
  series_count: number
  unread_issue_count: number
  excluded_thread_ids: number[]
  protected_series_count: number
}

export interface ReadingAbandonmentRestoreResponse {
  operation_id: number
  restored_thread_ids: number[]
  restored_issue_ids: number[]
}

/**
 * Build the stop-reading service bound to an HTTP client.
 *
 * Preview, commit and restore are the canonical transactional v2 operations
 * behind the unified Stop reading / Abandon actions. The client never
 * computes scope itself: the server preview names the affected series,
 * unread counts and shared commitments, and commit re-derives and verifies
 * that exact scope under the reader lock.
 */
export function createReadingAbandonmentsApi(client: HttpClient) {
  return {
    preview: (request: ReadingAbandonmentScopeRequest) =>
      client.post<ReadingAbandonmentPreview, ReadingAbandonmentScopeRequest>(
        '/v2/reading-abandonments/preview',
        request,
      ),
    commit: (request: ReadingAbandonmentCommitRequest) =>
      client.post<ReadingAbandonmentCommitResponse, ReadingAbandonmentCommitRequest>(
        '/v2/reading-abandonments',
        request,
      ),
    restore: (operationId: number) =>
      client.post<ReadingAbandonmentRestoreResponse>(`/v2/reading-abandonments/${operationId}/restore`),
  }
}

export const readingAbandonmentsApi = createReadingAbandonmentsApi(defaultHttpClient())
