import { normalizedSearch } from './keyNormalization'
import { queueKeys } from './queueKeys'
import { activityKeys } from './activityKeys'
import { comicVineKeys } from './comicVineKeys'
import { completedKeys } from './completedKeys'
import { customCblKeys } from './customCblKeys'
import { dependencyKeys } from './dependencyKeys'
import { excludedKeys } from './excludedKeys'
import { readerStatsKeys } from './readerStatsKeys'
import { readingGraphKeys } from './readingGraphKeys'
import { rollKeys } from './rollKeys'
import { sessionKeys } from './sessionKeys'
import { threadKeys } from './threadKeys'
import { coversKeys } from './coversKeys'
import { readingPlansKeys } from './readingPlansKeys'
import { cblSourcesKeys } from './cblSourcesKeys'
import { tagsKeys } from './tagsKeys'
import { crossoverKeys } from './crossoverKeys'
import { creatorKeys, creatorsKeys } from './creatorsKeys'
import { preferencesKeys } from './preferencesKeys'
import { releasesKeys } from './releasesKeys'
import { searchKeys } from './searchKeys'
import { issueDuplicateReconciliationKeys } from './issueDuplicateReconciliationKeys'

export type { QueuePageKeyOptions, QueueSort } from './queueKeys'
export type { CompletedPageKeyOptions } from './completedKeys'
export type { ExcludedPageKeyOptions } from './excludedKeys'
export type { ThreadIssuePageKeyOptions } from './threadKeys'

export const queryKeys = {
  queue: queueKeys,
  excluded: excludedKeys,
  completed: completedKeys,
  session: sessionKeys,
  activity: activityKeys,
  readerStats: readerStatsKeys,
  roll: rollKeys,
  demo: {
    /**
     * Guest demo (#2757) keys. The demo reads seeded product-owned sample data
     * with no user identity, so the keys stay constant and are never
     * invalidated by account-scoped mutations.
     */
    all: ['demo'] as const,
    roll: () => ['demo', 'roll'] as const,
  },
  thread: threadKeys,
  dependencies: dependencyKeys,
  readingOrders: {
    all: ['readingOrders'] as const,
    forThread: (threadId: number) => ['readingOrders', 'thread', threadId] as const,
  },
  comicVine: comicVineKeys,
  readerContext: {
    all: ['readerContext'] as const,
    detail: (issueId: number) => ['readerContext', issueId] as const,
  },
  /**
   * Owner-scoped issue-card projections (#4443/#4444). The key carries the
   * sorted, deduplicated visible issue ids so every mount point with the same
   * visible set shares one bounded batch instead of one request per row.
   */
  issueCards: {
    all: ['issueCards'] as const,
    list: (issueIds: number[]) =>
      ['issueCards', 'list', [...new Set(issueIds)].sort((a, b) => a - b)] as const,
  },
  covers: coversKeys,
  readingPlans: readingPlansKeys,
  cblSources: cblSourcesKeys,
  readingGraph: readingGraphKeys,
  customCBLs: customCblKeys,
  tags: tagsKeys,
  crossover: crossoverKeys,
  creator: creatorKeys,
  undo: {
    all: ['undo'] as const,
    snapshots: (sessionId: number | string) =>
      ['undo', 'snapshots', sessionId] as const,
  },
  creators: creatorsKeys,
  continuityCorrection: {
    groups: () => ['continuityCorrection', 'groups'] as const,
  },
  preferences: preferencesKeys,
  releases: releasesKeys,
  search: searchKeys,
  issueDuplicateReconciliation: issueDuplicateReconciliationKeys,
} as const
