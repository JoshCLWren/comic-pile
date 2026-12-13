import type { components } from '../generated/openapi'

/** Bulk exclusion provenance attached to an excluded queue thread (issue #5435). */
export interface ThreadQueueExclusionGroup {
  id: number
  source_kind: 'reading_list' | 'reading_plan' | 'crossover'
  source_id: number
  source_name: string
}

/** Queue browse filter: maintenance views plus upcoming releases (#6204, #6659). */
export type QueueBrowseFilter = 'all' | 'unmapped' | 'missing_cover' | 'upcoming'

/** One future unread issue carried by a Queue series row (#6659). */
export type ThreadUpcomingIssue = components['schemas']['ThreadUpcomingIssue']

/** Per-series upcoming release summary (#6659). */
export type ThreadUpcomingSummary = components['schemas']['ThreadUpcomingSummary']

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

/**
 * Represents a thread in list view (QueuePage).
 *
 * A deliberate subset of Thread — the list endpoint does not return
 * detail-only fields like reading_progress, next_unread_issue_id,
 * last_rating, or is_test to reduce payload
 * size for large lists.
 */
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
  /**
   * Future unread on-sale issues from the native Queue projection (#6659).
   * A native extension of the frozen Python list schema, like `maintenance`.
   */
  upcoming?: ThreadUpcomingSummary | null
}

/**
 * Narrow exact-ID thread summary returned by `POST /api/v2/threads:batchGet`
 * (#6684): only the thread id, its title and the canonical representative
 * cover URL (next-unread confirmed issue, else first confirmed cover).
 */
export interface ThreadSummaryItem {
  id: number
  title: string
  series_cover_image_url: string | null
}

/** Batch response for exact-ID thread summaries (#6684). */
export interface ThreadSummaryBatchResponse {
  threads: ThreadSummaryItem[]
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
