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
  /**
   * Session cover projections (#6111): surfaces that loaded a cover write its
   * exact provider URL to `issue(id)`; artwork-only surfaces reuse that cache.
   */
  covers: {
    all: ['covers'] as const,
    issue: (issueId: number) => ['covers', 'issue', issueId] as const,
  },
  readingPlans: {
    all: ['readingPlans'] as const,
    list: () => ['readingPlans', 'list'] as const,
    detail: (planId: number) => ['readingPlans', 'detail', planId] as const,
    reader: (planId: number) => ['readingPlans', 'reader', planId] as const,
    recovery: (planId: number) => ['readingPlans', 'recovery', planId] as const,
    releaseSources: (planId: number) =>
      ['readingPlans', 'release-sources', planId] as const,
  },
  cblSources: {
    all: ['cblSources'] as const,
    search: (query: string) => ['cblSources', 'search', normalizedSearch(query)] as const,
    /** One folder/search page of the shared catalog, addressed by stable params. */
    browse: (folder: string, query: string, page: number) =>
      ['cblSources', 'browse', folder, normalizedSearch(query), page] as const,
    detail: (listId: number, limit: number) =>
      ['cblSources', 'detail', listId, limit] as const,
    comicvineIssue: (comicvineIssueId: string) =>
      ['cblSources', 'comicvineIssue', comicvineIssueId] as const,
    comparison: (comicvineIssueIds: string[]) =>
      ['cblSources', 'comparison', comicvineIssueIds] as const,
    readingListCandidates: (listId: number) =>
      ['cblSources', 'readingListCandidates', listId] as const,
    preview: (listId: number) => ['cblSources', 'preview', listId] as const,
    /** Fresh existing-plan collision check for one source's adoption decision. */
    adoptionTargets: (listId: number) => ['cblSources', 'adoptionTargets', listId] as const,
    /** All CBL adoption previews; a direct read/rate changes their row labels. */
    previewAll: () => ['cblSources', 'preview'] as const,
    adoptionPlan: (
      listId: number,
      seriesDecisions: Record<string, boolean>,
      entryDecisions: Record<string, boolean>,
    ) => [
      'cblSources',
      'adoptionPlan',
      listId,
      Object.entries(seriesDecisions).sort(([a], [b]) => a.localeCompare(b)),
      Object.entries(entryDecisions).sort(([a], [b]) => a.localeCompare(b)),
    ] as const,
  },
  readingGraph: readingGraphKeys,
  customCBLs: customCblKeys,
  tags: {
    all: ['tags'] as const,
    /**
     * Canonical tag list key. `search` is normalized to a trimmed value (or
     * `null` when empty) so the inline picker always hashes one stable key.
     */
    list: (search?: string) => ['tags', 'list', normalizedSearch(search)] as const,
    detail: (tagId: number) => ['tags', 'detail', tagId] as const,
    usage: (tagId: number) => ['tags', 'usage', tagId] as const,
    /**
     * Canonical effective-tags key per target. Effective tags union direct
     * assignments with every inherited parent path (issue #3031); the key is
     * stable per target so assignment mutations can invalidate precisely.
     */
    effective: (targetType: string, targetId: number) =>
      ['tags', 'effective', targetType, targetId] as const,
    /**
     * Canonical bulk effective-tags key for every issue in one thread
     * (issue #3422). It sits under the `tags` prefix so
     * `invalidateAfterTagMutation` refreshes row chips alongside every other
     * effective-tags read.
     */
    effectiveForThreadIssues: (threadId: number) =>
      ['tags', 'effective', 'thread', threadId, 'issues'] as const,
  },
  crossover: {
    all: ['crossover'] as const,
    list: () => ['crossover', 'list'] as const,
    detail: (groupId: number) => ['crossover', 'detail', groupId] as const,
    groups: (threadIds: number[]) =>
      ['crossover', 'groups', [...threadIds].sort((a, b) => a - b)] as const,
    issues: (threadId: number) => ['crossover', 'issues', threadId] as const,
  },
  creator: {
    all: ['creator'] as const,
    /**
     * Canonical bounded creator detail key. The pagination cursor lives in
     * `pageParam`, not the key, so every page of one creator shares the
     * stable prefix and `limit` changes become a distinct query.
     */
    detail: (creatorKey: string, { limit }: { limit: number }) =>
      ['creator', 'detail', creatorKey, { limit }] as const,
  },
  undo: {
    all: ['undo'] as const,
    snapshots: (sessionId: number | string) =>
      ['undo', 'snapshots', sessionId] as const,
  },
  creators: {
    all: ['creators'] as const,
    /**
     * Canonical bounded personal creator discovery key (issue #2774). The
     * pagination cursor lives in `pageParam`, not the key, so every page of
     * one browse selection shares the stable prefix. `search` is normalized to
     * a trimmed value (or `undefined` when empty) so the key stays canonical.
     */
    list: (params: { search?: string; sort?: 'name' | 'ratings_count' | 'average_rating'; limit?: number; minRatings?: number }) =>
      ['creators', 'list', params] as const,
    /**
     * Auth-scoped creator showcase projection (#6513/#6514). Cleared on account
     * switch with the rest of the session cache; fetched once per visit.
     */
    showcase: () => ['creators', 'showcase'] as const,
    summaries: (keys: string[]) =>
      ['creators', 'summaries', [...keys].sort()] as const,
    /**
     * Canonical bounded personal creator comparison key (issue #3091).
     * Comparison is limited to 2-4 creators. Keys are sorted for stability.
     */
    compare: (keys: string[]) =>
      ['creators', 'compare', [...keys].sort()] as const,
    /**
     * Canonical bounded creator-team chemistry key (issue #3094). The
     * aggregation covers the authenticated user's whole library, so the key
     * carries no parameters beyond the domain prefix.
     */
    teamChemistry: () => ['creators', 'team-chemistry'] as const,
    /**
     * Canonical bounded personal taste-discovery key (issue #3093). The
     * aggregation covers the authenticated user's whole library, so the key
     * carries no parameters beyond the domain prefix.
     */
    discoveries: () => ['creators', 'discoveries'] as const,
    /**
     * Canonical creator metric drilldown key (issue #3176).
     * Supports different metric types with optional parameters for role, rating value, series, and pagination.
     */
    metric: (
      creatorKey: string,
      metricType: string,
      params?: {
        role?: string
        ratingValue?: string
        seriesKey?: string
        page?: number
        pageSize?: number
      }
    ) => {
      const normalizedParams: Record<string, string | number | undefined> = params ? { ...params } : {}
      // Remove undefined values to keep the key canonical
      Object.keys(normalizedParams).forEach(key => {
        if (normalizedParams[key] === undefined) {
          delete normalizedParams[key]
        }
      })
      return ['creators', 'metric', creatorKey, metricType, normalizedParams] as const
    },
    /**
     * Canonical creator rating distribution drilldown key (issue #3176).
     */
    ratingDistribution: (
      creatorKey: string,
      ratingValue: string,
      params?: { page?: number; pageSize?: number }
    ) => {
      const normalizedParams: Record<string, number | undefined> = params ? { ...params } : {}
      Object.keys(normalizedParams).forEach(key => {
        if (normalizedParams[key] === undefined) {
          delete normalizedParams[key]
        }
      })
      return ['creators', 'ratingDistribution', creatorKey, ratingValue, normalizedParams] as const
    },
    /**
     * Canonical creator role drilldown key (issue #3176).
     */
    roleStats: (
      creatorKey: string,
      role: string,
      params?: { page?: number; pageSize?: number }
    ) => {
      const normalizedParams: Record<string, number | undefined> = params ? { ...params } : {}
      Object.keys(normalizedParams).forEach(key => {
        if (normalizedParams[key] === undefined) {
          delete normalizedParams[key]
        }
      })
      return ['creators', 'roleStats', creatorKey, role, normalizedParams] as const
    },
    /**
     * Canonical creator series drilldown key (issue #3176).
     */
    seriesStats: (
      creatorKey: string,
      seriesKey: string,
      params?: { page?: number; pageSize?: number }
    ) => {
      const normalizedParams: Record<string, number | undefined> = params ? { ...params } : {}
      Object.keys(normalizedParams).forEach(key => {
        if (normalizedParams[key] === undefined) {
          delete normalizedParams[key]
        }
      })
      return ['creators', 'seriesStats', creatorKey, seriesKey, normalizedParams] as const
    },
    /**
     * Canonical creator series issue drill-down key (issue #3579). The
     * drill-down is reactive only while its group is expanded.
     */
    seriesIssues: (creatorKey: string, seriesKey: string) =>
      ['creators', 'seriesIssues', creatorKey, seriesKey] as const,
  },
  continuityCorrection: {
    groups: () => ['continuityCorrection', 'groups'] as const,
  },
  preferences: {
    all: ['preferences'] as const,
    detail: () => ['preferences', 'detail'] as const,
  },
  releases: {
    all: ['releases'] as const,
    pages: () => ['releases', 'pages'] as const,
    /**
     * Canonical infinite Releases list key. `offset` is intentionally
     * excluded so the key stays stable across offset pages; the offset lives
     * in `pageParam`, not the key. Changing `pageSize` becomes a distinct
     * query that resets to the first compatible page.
     */
    list: ({ pageSize }: { pageSize: number }) =>
      ['releases', 'pages', { pageSize }] as const,
    page: ({ offset, limit }: { offset: number; limit: number }) =>
      ['releases', 'pages', { offset, limit }] as const,
  },
  comicvine: {
    /** ComicVine series search; `offset` stays in `pageParam` so pagination is stable. */
    search: (query: string, pageSize: number, issueId?: number) =>
      ['comicvine', 'series', 'search', normalizedSearch(query), { pageSize, issueId: issueId ?? null }] as const,
    page: (query: string, offset: number, pageSize: number) => 
      ['comicvine', 'series', 'search', normalizedSearch(query), { offset, pageSize }] as const,
  },
  /** Collection search: `['search', <category>, normalizedTerm]`, one shared namespace. */
  search: {
    all: ['search'] as const,
    threads: (scope: 'active' | 'completed', term: string) =>
      ['search', 'threads', scope, normalizedSearch(term)] as const,
    readingLists: (term: string) => ['search', 'reading-lists', normalizedSearch(term)] as const,
    creators: (term: string) => ['search', 'creators', normalizedSearch(term)] as const,
  },
  issueDuplicateReconciliation: {
    all: ['issue-duplicate-reconciliation'] as const,
    detections: () => ['issue-duplicate-reconciliation', 'detections'] as const,
  },
} as const
