import type { components } from '../generated/openapi'

/** Bulk exclusion provenance attached to an excluded queue thread (issue #5435). */
export type ThreadQueueExclusionGroup = components['schemas']['QueueExclusionGroupRef']

/** Queue browse filter: maintenance views plus upcoming releases (#6204, #6659). */
export type QueueBrowseFilter = 'all' | 'unmapped' | 'missing_cover' | 'upcoming'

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
 * the generated OpenAPI schema is the only wire authority.
 */
export type ThreadListItem = components['schemas']['ThreadListItem']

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
