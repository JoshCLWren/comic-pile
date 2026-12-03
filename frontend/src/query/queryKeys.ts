import { normalizeActivityFilters, type ActivityFilters } from '../utils/activityFilters'

export type QueueSort = 'position' | 'alphabetical' | 'created'

export interface QueuePageKeyOptions {
  search?: string
  sort: QueueSort
  browse?: 'all' | 'unmapped' | 'missing_cover'
  pageToken?: string | null
  pageSize: number
}

export interface CompletedPageKeyOptions {
  search?: string
  sort: QueueSort
  pageToken?: string | null
  pageSize: number
}

export interface ExcludedPageKeyOptions {
  search?: string
  sort: QueueSort
  pageToken?: string | null
  pageSize: number
}

export interface ThreadIssuePageKeyOptions {
  pageToken?: string | null
  pageSize: number
  status?: 'read' | 'unread'
}

function normalizedSearch(search?: string): string | null {
  const value = search?.trim()
  return value ? value : null
}

export const queryKeys = {
  queue: {
    all: ['queue'] as const,
    pages: () => ['queue', 'pages'] as const,
    /** Authoritative `active_count` alone (#3261), beside `pages` so it never joins a page reset. */
    activeCount: () => ['queue', 'active-count'] as const,
    /**
     * Canonical bounded/infinite Queue list key. `pageToken` is intentionally
     * excluded so the key stays stable across cursor pages; the cursor lives in
     * `pageParam`, not the key. Changing `search`, `sort`, or `pageSize` becomes
     * a distinct query that resets to the first compatible page.
     */
    list: ({
      search,
      sort,
      browse = 'all',
      pageSize,
    }: {
      search?: string
      sort: QueueSort
      browse?: 'all' | 'unmapped' | 'missing_cover'
      pageSize: number
    }) =>
      [
        'queue',
        'pages',
        { search: normalizedSearch(search), sort, browse, pageSize },
      ] as const,
    page: ({ search, sort, browse = 'all', pageToken, pageSize }: QueuePageKeyOptions) =>
      [
        'queue',
        'pages',
        {
          search: normalizedSearch(search),
          sort,
          browse,
          pageToken: pageToken ?? null,
          pageSize,
        },
      ] as const,
  },
  /**
   * Series the reader removed from the active queue without deleting (#3807).
   * The rows are untouched, so this list is the discoverable library view they
   * are restored from; it therefore has to be refreshed whenever queue
   * membership changes, and it never participates in the active Queue loader.
   */
  excluded: {
    all: ['excluded'] as const,
    pages: () => ['excluded', 'pages'] as const,
    list: ({ search, sort, pageSize }: { search?: string; sort: QueueSort; pageSize: number }) =>
      ['excluded', 'pages', { search: normalizedSearch(search), sort, pageSize }] as const,
    page: ({ search, sort, pageToken, pageSize }: ExcludedPageKeyOptions) =>
      [
        'excluded',
        'pages',
        {
          search: normalizedSearch(search),
          sort,
          pageToken: pageToken ?? null,
          pageSize,
        },
      ] as const,
    /** Prefix for every scoped excluded-member-status read. */
    memberStatusAll: () => ['excluded', 'member-status'] as const,
    /**
     * Canonical key for resolving which specific thread IDs are currently
     * excluded, scoped to the requested member set. Used by container-level
     * bulk restore to determine restorable members without relying on a single
     * excluded-page snapshot.
     */
    memberStatus: (threadIds: number[]) =>
      ['excluded', 'member-status', [...new Set(threadIds)].sort((a, b) => a - b)] as const,
  },
  completed: {
    all: ['completed'] as const,
    pages: () => ['completed', 'pages'] as const,
    /**
     * Canonical bounded/infinite Completed list key. `pageToken` is intentionally
     * excluded so the key stays stable across cursor pages; the cursor lives in
     * `pageParam`, not the key. Changing `search`, `sort`, or `pageSize` becomes
     * a distinct query that resets to the first compatible page.
     */
    list: ({ search, sort, pageSize }: { search?: string; sort: QueueSort; pageSize: number }) =>
      ['completed', 'pages', { search: normalizedSearch(search), sort, pageSize }] as const,
    page: ({ search, sort, pageToken, pageSize }: CompletedPageKeyOptions) =>
      [
        'completed',
        'pages',
        {
          search: normalizedSearch(search),
          sort,
          pageToken: pageToken ?? null,
          pageSize,
        },
      ] as const,
  },
  session: {
    all: ['session'] as const,
    /**
     * Canonical event-derived session collection
     * (`GET /api/v2/readingSessions`). This replaces the retired v1 index
     * without reinstating its server session lifetime or pending state; the
     * cursor stays in `pageParam` and never in the key.
     */
    list: ({ pageSize }: { pageSize: number }) =>
      ['session', 'list', { pageSize }] as const,
    detail: (sessionId: number) => ['session', 'detail', sessionId] as const,
    /**
     * Canonical session snapshot list key. The session detail page and the
     * Roll undo list read the same snapshot rows, so every snapshot-changing
     * mutation invalidates this space and `undo.all` together.
     */
    snapshots: (sessionId: number | string) =>
      ['session', 'snapshots', sessionId] as const,
    /** Prefix of every session snapshot list, for scanning invalidations. */
    snapshotsAll: () => ['session', 'snapshots'] as const,
  },
  /**
   * Owner-scoped activity history (`GET /api/v2/activity`).
   *
   * The cursor lives in `pageParam`, not the key, so every activity page shares
   * one stable key and a refresh reloads the stream from its first page.
   * Normalized filters are part of the key: changing a filter starts a fresh
   * server-side stream instead of re-sorting cached pages in the browser.
   */
  activity: {
    all: ['activity'] as const,
    pages: () => ['activity', 'pages'] as const,
    list: ({ pageSize, filters }: { pageSize: number; filters?: ActivityFilters }) =>
      ['activity', 'pages', { pageSize, filters: normalizeActivityFilters(filters) }] as const,
  },
  /**
   * Reader-owned aggregates derived from the same activity stream as History
   * (#5694). Invalidated with activity after every read/unread/undo write.
   */
  readerStats: {
    all: ['readerStats'] as const,
    range: ({ days, timezone }: { days: number; timezone: string }) =>
      ['readerStats', 'range', { days, timezone }] as const,
  },
  roll: {
    all: ['roll'] as const,
    bootstrap: () => ['roll', 'bootstrap'] as const,
    dieState: () => ['roll', 'die-state'] as const,
    blockedPoolThreads: () => ['roll', 'blocked-pool-threads'] as const,
    /**
     * Cache-only timestamp of the latest committed die write (offer, snooze,
     * die command, reset, unsnooze). A pool projection fetched before it
     * describes the pre-write pool and must not be shown as current (#6029).
     */
    committedWriteAt: () => ['roll', 'committed-write-at'] as const,
    /**
     * Timestamp of the latest committed write that leaves the pool unchanged
     * (a plain roll with no passed series). Only that write may reuse the last
     * ready faces while its reads refresh; snoozes, die changes and other pool
     * writes must withhold them (#6029/#6107).
     */
    silentRefreshAt: () => ['roll', 'silent-refresh-at'] as const,
    eligibleIssueIds: (snoozedThreadIds: readonly number[] = []) =>
      ['roll', 'eligible-issue-ids', [...new Set(snoozedThreadIds)].sort((a, b) => a - b)] as const,
    /**
     * Prefix of every scoped eligible-pool query. Die commands can change the
     * bounded pool without changing the snooze list, so invalidation must span
     * every snoozed-value variant rather than one exact key.
     */
    eligibleIssueIdsAll: () => ['roll', 'eligible-issue-ids'] as const,
    /** Representative series covers for the bounded Roll snooze shelf. */
    snoozedSeriesCovers: (threadIds: readonly number[]) =>
      ['roll', 'snoozed-series-covers', [...new Set(threadIds)].sort((a, b) => a - b)] as const,
    issueCards: (issueIds: readonly number[]) =>
      ['roll', 'issue-cards', [...new Set(issueIds)]] as const,
    /**
     * Prefix of every scoped issue-card batch. The visible batch changes with
     * the eligible pool, so invalidation must span every exact id list.
     */
    issueCardsAll: () => ['roll', 'issue-cards'] as const,
    /**
     * Canonical session-scoped last-read cache (issue #2720). A successful
     * rate seeds it synchronously from the mutation response's
     * `roll_reconciliation.last_read` — before the authoritative bootstrap
     * refresh lands — and a later rating replaces it in place. It is a
     * cache-only projection of the v2 `last_read` contract, so a normal v2
     * bootstrap invalidation may refresh the authoritative value afterward
     * without clobbering a newer rate.
     */
    lastRead: () => ['roll', 'last-read'] as const,
  },
  demo: {
    /**
     * Guest demo (#2757) keys. The demo reads seeded product-owned sample data
     * with no user identity, so the keys stay constant and are never
     * invalidated by account-scoped mutations.
     */
    all: ['demo'] as const,
    roll: () => ['demo', 'roll'] as const,
  },
  thread: {
    all: ['thread'] as const,
    /**
     * Canonical prefix for advisory possible-existing-volume checks (#3612).
     *
     * The prefix is the invalidation boundary: creating, renaming, or deleting
     * a series changes which existing editions the Add Series and Edit/Rename
     * forms should warn about.
     */
    duplicateChecks: () => ['thread', 'potential-duplicates'] as const,
    /** One advisory lookup, keyed by the normalized candidate identity. */
    potentialDuplicates: (params: {
      title: string
      comicvine_volume_id?: number
      exclude_thread_id?: number
    }) =>
      [
        'thread',
        'potential-duplicates',
        {
          title: params.title.trim(),
          comicvine_volume_id: params.comicvine_volume_id ?? null,
          exclude_thread_id: params.exclude_thread_id ?? null,
        },
      ] as const,
    list: () => ['thread', 'list'] as const,
    summaries: () => ['thread', 'summary'] as const,
    summary: (threadId: number) => ['thread', 'summary', threadId] as const,
    details: () => ['thread', 'detail'] as const,
    detail: (threadId: number) => ['thread', 'detail', threadId] as const,
    issuePages: (threadId: number) => ['thread', threadId, 'issues'] as const,
    /** Read-only, exact owned-issue entry points shared by Queue and Roll. */
    nextUnreadIssue: (threadId: number) => ['thread', threadId, 'issues', 'next-unread'] as const,
    manualIssue: (issueId: number) => ['thread', 'manual-issue', issueId] as const,
    directReadBrowse: (threadId: number) => ['thread', threadId, 'issues', 'manual-browse'] as const,
    /**
     * Canonical prefix for status-filtered paged issue reads. The filter is
     * appended as `{ status }` so each filter owns a distinct page cursor.
     */
    issuePagesPaged: (threadId: number) =>
      ['thread', threadId, 'issues', 'paged'] as const,
    /** Canonical key for the all-pages-drained issue array (IssueToggleList). */
    issuePagesAll: (threadId: number) =>
      ['thread', threadId, 'issues', 'all'] as const,
    /**
     * Canonical key for the bulk per-issue ComicVine creator-credits read
     * that serves the thread issue list's creator column (#3461). Kept out
     * of the `issuePages` prefix so page-shape cache updates never touch it.
     */
    issueCreators: (threadId: number) =>
      ['thread', threadId, 'issue-creators'] as const,
    issuePage: (
      threadId: number,
      { pageToken, pageSize, status }: ThreadIssuePageKeyOptions,
    ) =>
      [
        'thread',
        threadId,
        'issues',
        {
          pageToken: pageToken ?? null,
          pageSize,
          status: status ?? null,
        },
      ] as const,
  },
  dependencies: {
    all: ['dependencies'] as const,
    readingBoundaries: (threadIds: number[]) =>
      ['dependencies', 'reading-boundaries', [...new Set(threadIds)].sort((a, b) => a - b)] as const,
    readingBoundariesAll: () => ['dependencies', 'reading-boundaries'] as const,
    readingBoundaryEvaluator: () => ['dependencies', 'reading-boundary-evaluator'] as const,
    blockingBatchAll: () => ['dependencies', 'blocking-batch'] as const,
    list: () => ['dependencies', 'list'] as const,
    forThread: (threadId: number) => ['dependencies', 'thread', threadId] as const,
    blocking: (threadId: number) => ['dependencies', 'blocking', threadId] as const,
    blockingBatch: (threadIds: number[]) =>
      ['dependencies', 'blocking-batch', [...threadIds].sort((a, b) => a - b)] as const,
    connected: (threadId: number) => ['dependencies', 'connected', threadId] as const,
    search: (query: string) => ['dependencies', 'search', normalizedSearch(query)] as const,
    issues: (threadId: number) => ['dependencies', 'issues', threadId] as const,
  },
  readingOrders: {
    all: ['readingOrders'] as const,
    forThread: (threadId: number) => ['readingOrders', 'thread', threadId] as const,
  },
  comicVine: {
    all: ['comicVine'] as const,
    issueIntelligence: (issueId: number) =>
      ['comicVine', 'issueIntelligence', issueId] as const,
    issueIdentity: (issueId: number) =>
      ['comicVine', 'issueIdentity', issueId] as const,
    seriesMappingPreview: (
      originIssueId: number,
      provider: string,
      providerSeriesExternalId: string,
    ) =>
      [
        'comicVine',
        'seriesMappingPreview',
        { originIssueId, provider, providerSeriesExternalId },
      ] as const,
    /**
     * Canonical key for the anchor issue a thread-level Map series repair (issue
     * #2773) derives from the thread's own issues. It is read only while the
     * repair dialog is open, so Queue rendering never pays per-card issue fetches.
     */
    queueSeriesOrigin: (threadId: number) => ['comicVine', 'queueSeriesOrigin', threadId] as const,
    /**
     * Server truth about whether the caller already owns one ComicVine volume.
     * The add-series dialog reads it while the confirm step is open to choose
     * between "already in your queue" and "creates a new series" copy (#3854),
     * so an import must invalidate it whenever it changes that answer.
     */
    importStatus: (volumeId: number) => ['comicVine', 'importStatus', volumeId] as const,
  },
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
  /**
   * Read-only prospective reading graph for a CBL adoption (#4020).
   *
   * The key includes the included source positions and the reader's series
   * answers, so each choice asks the server for the graph that answer produces
   * instead of re-deriving eligibility in the browser.
   */
  readingGraph: {
    all: ['readingGraph'] as const,
    status: () => ['readingGraph', 'status'] as const,
    preview: (
      sourceListId: number,
      includedPositions: number[],
      choices: Record<string, string>,
    ) => [
      'readingGraph',
      'preview',
      sourceListId,
      [...includedPositions].sort((left, right) => left - right),
      Object.entries(choices).sort(([left], [right]) => left.localeCompare(right)),
    ] as const,
  },
  customCBLs: {
    readers: () => ['customCBLs', 'reader'] as const,
    reader: (id: number) => ['customCBLs', 'reader', id] as const,
    all: ['customCBLs'] as const,
    list: () => ['customCBLs', 'list'] as const,
    detail: (listId: number) => ['customCBLs', 'detail', listId] as const,
    replacementPreview: (listId: number, sourceId: number) => ['customCBLs', 'replacementPreview', listId, sourceId] as const,
    issueSearch: (query: string) =>
      ['customCBLs', 'issueSearch', normalizedSearch(query)] as const,
    /**
     * Canonical key for a batched membership check: which requested threads
     * appear in any other owned reading list, scoped to the member set.
     */
    threadMemberships: (threadIds: number[], excludeListId?: number) =>
      [
        'customCBLs',
        'thread-memberships',
        [...new Set(threadIds)].sort((a, b) => a - b),
        excludeListId ?? null,
      ] as const,
  },
  taste: {
    all: ['taste'] as const,
    discoveries: () => ['taste', 'discoveries'] as const,
  },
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
  identityInbox: {
    all: ['identityInbox'] as const,
    list: ({ offset, limit }: { offset: number; limit: number }) =>
      ['identityInbox', 'list', { offset, limit }] as const,
    search: (query: string, issueId: number) =>
      ['identityInbox', 'search', { query: query.trim(), issueId }] as const,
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
    search: (query: string, pageSize: number) => ['comicvine', 'series', 'search', normalizedSearch(query), { pageSize }] as const,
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
