/**
 * Re-export barrel for the frontend types (#7424).
 *
 * Each area keeps its types in its own file in this directory. Add a new type
 * to the file for its area, not to this barrel. Add a new area file to the
 * re-export list below.
 */

export type * from './auth'
export type * from './creators'
export type * from './dependencies'
export type * from './issue'
export type * from './queueExclusion'
export type * from './readingMode'
export type * from './session'
export * from './thread'

export type { RollResponse, RollResultView, RollWriteThrough, SetCurrentIssueResponse } from './roll'

export type {
  QueueBrowseFilter,
  ThreadListItem,
  ThreadListResponse,
  ThreadMaintenanceIssue,
  ThreadMaintenanceSummary,
  ThreadQueueExclusionGroup,
  ThreadSummaryBatchResponse,
  ThreadSummaryItem,
  ThreadUpcomingIssue,
  ThreadUpcomingSummary,
} from './threadQueue'

/**
 * Reader-context response types come from the handler-coupled OpenAPI contract
 * (#6759). Re-exported here for existing type imports.
 */
export type {
  ReaderContextCrossover,
  ReaderContextCrossoverMembership,
  ReaderContextCrossoverNextMember,
  ReaderContextEdge,
  ReaderContextLocalChain,
  ReaderContextLocalIssue,
  ReaderContextNextMember,
  ReaderContextPreviousIssue,
  ReaderContextRecentRating,
  ReaderContextResponse,
  ReaderContextSeries,
} from '../services/api-reader-context'
