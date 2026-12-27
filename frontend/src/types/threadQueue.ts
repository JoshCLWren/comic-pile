import type { components } from '../generated/openapi'

/** Bulk exclusion provenance attached to an excluded queue thread (issue #5435). */
export type ThreadQueueExclusionGroup = components['schemas']['QueueExclusionGroupRef']

/** Queue browse filter: maintenance, upcoming, blocked and ready views (#6204, #6659, #7828). */
export type QueueBrowseFilter = components['schemas']['ThreadBrowseParam']

/** One future unread issue carried by a Queue series row (#6659). */
export type ThreadUpcomingIssue = components['schemas']['ThreadUpcomingIssue']

/** Per-series upcoming release summary (#6659). */
export type ThreadUpcomingSummary = components['schemas']['ThreadUpcomingSummary']

/** One exact issue surfaced by a Queue maintenance filter. */
export type ThreadMaintenanceIssue = components['schemas']['ThreadMaintenanceIssue']

/** Per-series unmapped / missing-cover counts and direct-access issue rows. */
export type ThreadMaintenanceSummary = components['schemas']['ThreadMaintenanceSummary']

/**
 * Represents a thread in list view (QueuePage).
 *
 * Canonical handler-documented item shape from GET /api/v2/threads (#6756):
 * the generated OpenAPI schema is the only wire authority. The publication
 * projection (#7404) is an additive runtime field the server ships ahead of
 * the next contract regeneration, narrowed here instead of hand-editing the
 * generated snapshot.
 */
type GeneratedThreadListItem = components['schemas']['ThreadListItem']

/** Next solicited issue reported by the publication projection (#7404). */
export interface SeriesNextIssue {
  issue_number: string
  store_date?: string | null
  foc_date?: string | null
}

/** Publication status and solicitation, additive to the generated schema. */
export interface SeriesPublication {
  status:
    | 'ongoing'
    | 'hiatus'
    | 'ended'
    | 'probably_active'
    | 'probably_ended'
    | 'unknown'
    | string
  label: string
  source: 'metron' | 'comicvine_release_gap' | 'none' | string
  year_end?: number | null
  next_issue?: SeriesNextIssue | null
}

export type QueueSeriesMetadata = NonNullable<
  GeneratedThreadListItem['series_metadata']
> & { publication?: SeriesPublication | null }

export type ThreadListItem = Omit<GeneratedThreadListItem, 'series_metadata'> & {
  series_metadata?: QueueSeriesMetadata | null
}

/**
 * Narrow exact-ID thread summary returned by `POST /api/v2/threads:batchGet`
 * (#6684): only the thread id, its title and the canonical representative
 * cover URL (next-unread confirmed issue, else first confirmed cover).
 */
export type ThreadSummaryItem = components['schemas']['ThreadSummary']

/** Batch response for exact-ID thread summaries (#6684). */
export type ThreadSummaryBatchResponse = components['schemas']['ThreadSummaryBatchResponse']

/** Canonical paginated threads collection response (#6756). */
export type ThreadListResponse = components['schemas']['ThreadListResponse']
