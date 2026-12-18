import { QueryClient, QueryObserver } from '@tanstack/react-query'
import { describe, expect, it, vi } from 'vitest'
import {
  applyEditedThreadToQueuePages,
  applyIssueCardMutation,
  applyRatedThreadCache,
  applyUpdatedThreadCache,
  invalidateAfterIssueEdit,
  invalidateAfterReaderProgress,
  invalidateAfterIssueMappingChange,
  invalidateAfterQueueMovement,
  invalidateAfterResumeRecovery,
  invalidateAfterThreadMetadataEdit,
  invalidateAfterUndo,
  applyCreatedCustomCBL,
  applyUpdatedCustomCBL,
  applyDeletedCustomCBL,
  invalidateSessionRecoveryCache,
  clearComicVineIssueIntelligence,
  clearComicVineIssueIntelligenceMany,
} from '../query/cacheEffects'
import {
  invalidateRollResourcesAfterSnooze,
  applyCommittedRollDie,
  markRollSilentRefresh,
} from '../query/rollCacheEffects'
import { queryKeys } from '../query/queryKeys'
import type { RateResponsePayload, Thread } from '../types'
import type { CustomCBL } from '../services/api-custom-cbl'

const thread: Thread = {
  id: 7,
  title: 'Mister Miracle',
  issues_remaining: 4,
  total_issues: 12,
  queue_position: 3,
  status: 'active',
  is_blocked: false,
  blocking_reasons: [],
  last_activity_at: null,
  last_rating: null,
  notes: null,
  is_test: false,
  created_at: '2026-08-03T00:00:00Z',
}

function createSpiedClient() {
  const client = new QueryClient()
  const setQueryData = vi.spyOn(client, 'setQueryData')
  const cancelQueries = vi.spyOn(client, 'cancelQueries').mockResolvedValue()
  const invalidateQueries = vi.spyOn(client, 'invalidateQueries').mockResolvedValue()
  const removeQueries = vi.spyOn(client, 'removeQueries').mockResolvedValue()
  const resetQueries = vi.spyOn(client, 'resetQueries').mockResolvedValue()

  return { client, setQueryData, cancelQueries, invalidateQueries, removeQueries, resetQueries }
}

function createPendingAffinityClient() {
  const spies = createSpiedClient()
  spies.invalidateQueries.mockImplementation((filters) => {
    const queryKey = (filters as { queryKey?: readonly unknown[] } | undefined)?.queryKey
    if (queryKey?.[0] === 'affinity') {
      return new Promise<void>(() => {})
    }
    return Promise.resolve()
  })
  return spies
}

describe('canonical query keys', () => {
  it('represents every retained resource dimension without a Collections family', () => {
    expect(queryKeys).not.toHaveProperty('collections')

    expect(queryKeys.session.all).toEqual(['session'])
    expect(queryKeys.session.detail(9)).toEqual(['session', 'detail', 9])
    expect(queryKeys.session.snapshots(9)).toEqual(['session', 'snapshots', 9])
    expect(queryKeys.session.snapshotsAll()).toEqual(['session', 'snapshots'])

    expect(queryKeys.queue.all).toEqual(['queue'])
    expect(queryKeys.queue.pages()).toEqual(['queue', 'pages'])
    expect(
      queryKeys.queue.page({
        search: '   ',
        sort: 'position',
        pageSize: 25,
      }),
    ).toEqual([
      'queue',
      'pages',
      { search: null, sort: 'position', pageToken: null, pageSize: 25, browse: 'all' },
    ])
    expect(
      queryKeys.queue.page({
        search: '  Batman  ',
        sort: 'alphabetical',
        pageToken: 'page-2',
        pageSize: 50,
        browse: 'unmapped',
      }),
    ).toEqual([
      'queue',
      'pages',
      {
        search: 'Batman', sort: 'alphabetical', pageToken: 'page-2', pageSize: 50,
        browse: 'unmapped',
      },
    ])

    expect(queryKeys.roll.all).toEqual(['roll'])

    expect(queryKeys.completed.all).toEqual(['completed'])
    expect(queryKeys.completed.pages()).toEqual(['completed', 'pages'])
    expect(
      queryKeys.completed.list({ sort: 'created', pageSize: 25 }),
    ).toEqual(['completed', 'pages', { search: null, sort: 'created', pageSize: 25 }])
    expect(
      queryKeys.completed.page({
        search: '   ',
        sort: 'created',
        pageSize: 25,
      }),
    ).toEqual([
      'completed',
      'pages',
      { search: null, sort: 'created', pageToken: null, pageSize: 25 },
    ])
    expect(
      queryKeys.completed.page({
        search: '  Saga  ',
        sort: 'created',
        pageToken: 'page-2',
        pageSize: 50,
      }),
    ).toEqual([
      'completed',
      'pages',
      {
        search: 'Saga',
        sort: 'created',
        pageToken: 'page-2',
        pageSize: 50,
      },
    ])

    expect(queryKeys.thread.all).toEqual(['thread'])
    expect(queryKeys.thread.summaries()).toEqual(['thread', 'summary'])
    expect(queryKeys.thread.summary(7)).toEqual(['thread', 'summary', 7])
    expect(queryKeys.thread.details()).toEqual(['thread', 'detail'])
    expect(queryKeys.thread.detail(7)).toEqual(['thread', 'detail', 7])
    expect(queryKeys.thread.issuePages(7)).toEqual(['thread', 7, 'issues'])
    expect(queryKeys.thread.issuePage(7, { pageSize: 30 })).toEqual([
      'thread',
      7,
      'issues',
      { pageToken: null, pageSize: 30, status: null },
    ])
    expect(
      queryKeys.thread.issuePage(7, {
        pageToken: 'issues-2',
        pageSize: 15,
        status: 'unread',
      }),
    ).toEqual([
      'thread',
      7,
      'issues',
      { pageToken: 'issues-2', pageSize: 15, status: 'unread' },
    ])

    expect(queryKeys.dependencies.all).toEqual(['dependencies'])
    expect(queryKeys.dependencies.forThread(7)).toEqual([
      'dependencies',
      'thread',
      7,
    ])
    expect(queryKeys.dependencies.blocking(7)).toEqual([
      'dependencies',
      'blocking',
      7,
    ])
  })

  // Regression (#6897 repair): a pure move of a key group into a sibling file
  // must not change any key tuple value. In particular the ComicVine series
  // search keeps its historical lowercase `'comicvine'` first segment, which
  // is distinct from the `'comicVine'` prefix of `comicVine.all`; changing it
  // would orphan cached searches and widen `comicVine.all` invalidation to
  // them.
  it('pins moved key groups to their pre-move tuple values (#6897)', () => {
    expect(queryKeys.comicVine.all).toEqual(['comicVine'])
    expect(queryKeys.comicVine.search('  Batman  ', 20)).toEqual([
      'comicvine', 'series', 'search', 'Batman', { pageSize: 20, issueId: null },
    ])
    expect(queryKeys.comicVine.search('Batman', 20, 9)).toEqual([
      'comicvine', 'series', 'search', 'Batman', { pageSize: 20, issueId: 9 },
    ])
    expect(queryKeys.comicVine.page('  Batman  ', 40, 20)).toEqual([
      'comicvine', 'series', 'search', 'Batman', { offset: 40, pageSize: 20 },
    ])
    expect(queryKeys.comicVine.search('Batman', 20)[0]).not.toBe(queryKeys.comicVine.all[0])

    expect(queryKeys.demo.all).toEqual(['demo'])
    expect(queryKeys.demo.roll()).toEqual(['demo', 'roll'])

    expect(queryKeys.readingOrders.all).toEqual(['readingOrders'])
    expect(queryKeys.readingOrders.forThread(7)).toEqual(['readingOrders', 'thread', 7])

    expect(queryKeys.readerContext.all).toEqual(['readerContext'])
    expect(queryKeys.readerContext.detail(12)).toEqual(['readerContext', 12])

    expect(queryKeys.issueCards.all).toEqual(['issueCards'])
    expect(queryKeys.issueCards.list([9, 3, 9, 3])).toEqual(['issueCards', 'list', [3, 9]])

    expect(queryKeys.undo.all).toEqual(['undo'])

    expect(queryKeys.releaseSubscriptions.sources(4)).toEqual(['releaseSubscriptions', 'sources', 4])
    expect(queryKeys.releaseSubscriptions.syncStatus()).toEqual(['releaseSubscriptions', 'syncStatus'])
  })

})

describe('targeted cache effects', () => {
  it('keeps an edited finished series current in its separately cached pages', () => {
    const client = new QueryClient()
    const listKey = queryKeys.completed.list({ sort: 'created', pageSize: 50 })
    const completed = { ...thread, status: 'completed' as const }
    client.setQueryData(listKey, {
      pages: [{ threads: [completed], next_page_token: null, active_count: 0 }],
      pageParams: [null],
    })

    const edited = { ...completed, title: 'Mister Miracle: Renamed' }
    applyEditedThreadToQueuePages(client, edited)

    const cached = client.getQueryData<{ pages: Array<{ threads: Thread[] }> }>(listKey)
    expect(cached?.pages[0]?.threads[0]?.title).toBe('Mister Miracle: Renamed')
    expect(client.getQueryData(queryKeys.thread.detail(thread.id))).toEqual(edited)
  })

  it('uses an authoritative rating response and reconciles open views after progress changes', async () => {
    const { client, setQueryData, invalidateQueries, resetQueries } = createSpiedClient()

    await applyRatedThreadCache(client, thread)

    expect(setQueryData).toHaveBeenNthCalledWith(
      1,
      queryKeys.thread.detail(thread.id),
      expect.any(Function),
    )
    expect(setQueryData).toHaveBeenNthCalledWith(
      2,
      queryKeys.thread.summary(thread.id),
      expect.any(Function),
    )
    // Native v2 returns thread progress, not the full detail representation.
    // Rating may update progress but must never replace authoritative metadata
    // with synthetic adapter values (such as queue_position: 0).
    // SAFETY: The preceding spy assertions verify the detail-cache argument is
    // a function updater. The test calls it with a valid Thread fixture.
    const update = setQueryData.mock.calls[0]?.[1] as (current: Thread) => Thread
    const existing: Thread = {
      ...thread,
      queue_position: 27,
      created_at: '2025-01-01T00:00:00Z',
    }
    expect(update(existing)).toMatchObject({
      queue_position: 27,
      created_at: '2025-01-01T00:00:00Z',
      issues_remaining: thread.issues_remaining,
      last_rating: thread.last_rating,
    })

    // Exact-count guard: every invalidation below is intentional; an
    // accidental extra key (or a dropped one) must fail this test.
    expect(invalidateQueries).toHaveBeenCalledTimes(17)
    // Reader-progress reconciliation refreshes the Finished Series shelf for
    // direct reads that complete a series; rating keeps its own conditional
    // reset when it marks a series completed.
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.completed.pages() })
    // A rating writes a new "After rating" snapshot (#3468), so both the Roll
    // undo list (`undo.all`) and the session view's snapshot list
    // (`session.snapshotsAll`) must stop serving the pre-rating list.
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.undo.all })
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.session.snapshotsAll(),
    })
    // Rating marks the issue read, so canonical reading boundaries must
    // recompute instead of retaining the pre-rating blocker.
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.dependencies.all })
    // Affinity estimates refit exactly once on the changed rating history (#7023).
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.affinity.all })
    const affinityCalls = invalidateQueries.mock.calls.filter(
      (call) => (call[0] as { queryKey?: readonly unknown[] } | undefined)?.queryKey?.[0] === 'affinity',
    )
    expect(affinityCalls).toHaveLength(1)
    // Regression (#5264): open views must reconcile without a hard reload.
    // The paginated Queue is reset, never merely invalidated, so its loaded
    // pages cannot be refetched through stale cursors after a reorder (#933).
    expect(resetQueries).toHaveBeenCalledTimes(1)
    expect(resetQueries).toHaveBeenCalledWith({ queryKey: queryKeys.queue.all })
    expect(resetQueries).not.toHaveBeenCalledWith({ queryKey: queryKeys.completed.pages() })
    expect(resetQueries).not.toHaveBeenCalledWith({ queryKey: queryKeys.excluded.pages() })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.roll.eligibleIssueIdsAll() })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.roll.issueCardsAll() })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.roll.dieState(), exact: true })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.roll.lastRead(), exact: true })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.activity.all })
    // Reader Stats is derived from the same completed read (#5694) and must
    // reconcile with History after a rating.
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.readerStats.all })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.customCBLs.all })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.issueCards.all })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.session.all })
  })

  it('seeds the session last-read cache from a committed rate', async () => {
    const { client } = createSpiedClient()
    const rated: RateResponsePayload = {
      ...thread,
      last_rating: 4,
      roll_reconciliation: {
        last_read: {
          issue_id: 31,
          issue_number: '5',
          read_at: '2026-08-03T18:30:00Z',
          thread_id: thread.id,
          thread_title: thread.title,
        },
      },
    }
    await applyRatedThreadCache(client, rated)

    expect(client.getQueryData(queryKeys.roll.lastRead())).toEqual(rated)
  })

  it('does not clobber a newer last-read record when a rate lacks reconciliation data', async () => {
    const { client } = createSpiedClient()
    const existing: RateResponsePayload = {
      ...thread,
      last_rating: 3,
      roll_reconciliation: {
        last_read: {
          issue_id: 41,
          issue_number: '9',
          read_at: '2026-08-04T10:00:00Z',
          thread_id: thread.id,
          thread_title: thread.title,
        },
      },
    }
    client.setQueryData(queryKeys.roll.lastRead(), existing)

    await applyRatedThreadCache(client, thread)

    expect(client.getQueryData(queryKeys.roll.lastRead())).toEqual(existing)
  })

  it('updates a thread and narrowly refreshes queue and roll state', async () => {
    const { client, setQueryData, invalidateQueries, resetQueries } = createSpiedClient()

    await applyUpdatedThreadCache(client, thread)

    expect(setQueryData).toHaveBeenCalledTimes(2)
    expect(invalidateQueries).toHaveBeenCalledTimes(3)
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.queue.pages(),
    })
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.roll.eligibleIssueIdsAll(),
    })
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.roll.issueCardsAll(),
    })
    expect(resetQueries).not.toHaveBeenCalled()
  })

  it('invalidates completed pages when a direct read finishes a series issue (#5264)', async () => {
    const { client, invalidateQueries, resetQueries } = createSpiedClient()

    const response = {
      die_after: null,
      final_rating: null,
      issue: {
        issue_id: 12,
        thread_id: thread.id,
        issue_number: '12',
        status: 'read',
        read_at: '2026-08-03T10:00:00Z',
        rating: null,
        has_confirmed_identity: false,
        mapping_state: 'none',
        comicvine_issue_id: null,
        cover_image_url: null,
        thread_title: thread.title,
      },
      rating_event_created: false,
      read_event_created: true,
      replayed: false,
      thread: {
        thread_id: thread.id,
        issues_remaining: 0,
        status: 'completed',
        last_rating: null,
        reading_progress: '12/12',
        next_unread_issue_id: null,
      },
    } satisfies Parameters<typeof applyIssueCardMutation>[1]

    client.setQueryData(queryKeys.thread.detail(thread.id), { ...thread, last_rating: 4 })
    client.setQueryData(queryKeys.thread.summary(thread.id), { ...thread, last_rating: 4 })
    await applyIssueCardMutation(client, response)

    for (const key of [queryKeys.thread.detail(thread.id), queryKeys.thread.summary(thread.id)]) {
      expect(client.getQueryData(key)).toMatchObject({
        last_rating: null,
        issues_remaining: 0,
        reading_progress: '12/12',
      })
    }
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.readerContext.all })

    // Direct reads go through the shared reader-progress reconciliation, so the
    // separately mounted Finished Series shelf must refresh without a reset.
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.completed.pages() })
    expect(resetQueries).not.toHaveBeenCalledWith({ queryKey: queryKeys.completed.pages() })

    // Parent views that render the read label from their own query (rather than
    // from the shared card) must refresh too, or a saved read leaves CBL preview labels stale (#4445).
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.cblSources.previewAll() })

    const affinityCalls = invalidateQueries.mock.calls.filter(
      (call) => (call[0] as { queryKey?: readonly unknown[] } | undefined)?.queryKey?.[0] === 'affinity',
    )
    expect(affinityCalls).toHaveLength(1)
  })

  it('resolves rating, direct-read, and undo cache effects without awaiting a pending affinity refetch', async () => {
    const directReadResponse = {
      die_after: null,
      final_rating: null,
      issue: {
        issue_id: 12,
        thread_id: thread.id,
        issue_number: '1',
        status: 'read',
        read_at: '2026-08-03T10:00:00Z',
        rating: 4,
        has_confirmed_identity: false,
        mapping_state: 'none',
        comicvine_issue_id: null,
        cover_image_url: null,
        thread_title: thread.title,
      },
      rating_event_created: true,
      read_event_created: false,
      replayed: false,
      thread: {
        thread_id: thread.id,
        issues_remaining: thread.issues_remaining - 1,
        status: 'active',
        last_rating: 4,
        reading_progress: '1/12',
        next_unread_issue_id: null,
      },
    } satisfies Parameters<typeof applyIssueCardMutation>[1]

    const cases: Array<[string, (client: QueryClient) => Promise<void>]> = [
      ['rated thread', (client) => applyRatedThreadCache(client, { ...thread, last_rating: 4 })],
      ['direct read', (client) => applyIssueCardMutation(client, directReadResponse)],
      ['undo', (client) => invalidateAfterUndo(client)],
    ]
    for (const [label, run] of cases) {
      const { client, invalidateQueries } = createPendingAffinityClient()
      await run(client)
      const affinityCalls = invalidateQueries.mock.calls.filter(
        (call) => (call[0] as { queryKey?: readonly unknown[] } | undefined)?.queryKey?.[0] === 'affinity',
      )
      expect(affinityCalls, label).toHaveLength(1)
    }
  })

  it('restarts an initial canonical blocker request that began before the read committed (#5537)', async () => {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const key = queryKeys.dependencies.readingBoundaries([7])
    let resolveOld!: (value: string) => void
    const oldRequest = new Promise<string>((resolve) => { resolveOld = resolve })
    const queryFn = vi.fn<() => Promise<string>>()
      .mockReturnValueOnce(oldRequest)
      .mockResolvedValue('available')
    const observer = new QueryObserver(client, { queryKey: key, queryFn })
    const unsubscribe = observer.subscribe(() => undefined)
    try {
      expect(queryFn).toHaveBeenCalledTimes(1)
      await invalidateAfterReaderProgress(client)
      expect(queryFn).toHaveBeenCalledTimes(2)
      expect(client.getQueryData(key)).toBe('available')
      resolveOld('blocked')
      await oldRequest
      expect(client.getQueryData(key)).toBe('available')
    } finally {
      resolveOld('blocked')
      unsubscribe()
      client.clear()
    }
  })

  it('restarts a canonical projection with cached data that began before the read committed (#5865)', async () => {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const key = queryKeys.dependencies.readingBoundaries([7])
    // An already-open Thread/Queue surface has cached this projection and can
    // start a refetch before the direct read commits. Unlike the initial-load
    // case (#5537), TanStack cancels the active fetch when cached data exists;
    // this guards that #5865 cached-data path stays fresh without a reload.
    client.setQueryData(key, 'stale-next')
    let resolveOld!: (value: string) => void
    const oldRequest = new Promise<string>((resolve) => { resolveOld = resolve })
    const queryFn = vi.fn<() => Promise<string>>()
      .mockReturnValueOnce(oldRequest)
      .mockResolvedValue('fresh-next')
    const observer = new QueryObserver(client, { queryKey: key, queryFn })
    const unsubscribe = observer.subscribe(() => undefined)
    try {
      expect(client.getQueryData(key)).toBe('stale-next')
      expect(queryFn).toHaveBeenCalledTimes(1)
      await invalidateAfterReaderProgress(client)
      expect(queryFn).toHaveBeenCalledTimes(2)
      expect(client.getQueryData(key)).toBe('fresh-next')
      resolveOld('stale-next')
      await oldRequest
      expect(client.getQueryData(key)).toBe('fresh-next')
    } finally {
      resolveOld('stale-next')
      unsubscribe()
      client.clear()
    }
  })

  it('invalidates edited issue surfaces and reconciles open views after read/progress edits', async () => {
    const { client, invalidateQueries, resetQueries } = createSpiedClient()

    await invalidateAfterIssueEdit(client, thread.id)

    // Exact-count guard: issue pages/creators/detail/summary plus the shared
    // reader-progress pass; dropped keys or extra invalidations fail here.
    // Issue edits do not reorder the Queue, so they invalidate (not reset) it.
    expect(invalidateQueries).toHaveBeenCalledTimes(19)
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.thread.issuePages(thread.id),
    })
    // Issue mutations can change which issues carry confirmed provider
    // credits, so the bulk creator-credits map refreshes with the pages (#3461).
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.thread.issueCreators(thread.id),
    })
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.thread.detail(thread.id),
      exact: true,
    })
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.thread.summary(thread.id),
      exact: true,
    })
    // Regression (#5264): read/progress edits must reconcile Queue, Roll,
    // History/activity, and plan/list reader state across open views.
    // Only rating resets the Queue; issue edits keep isInvalidated semantics.
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.queue.all })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.roll.eligibleIssueIdsAll() })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.roll.issueCardsAll() })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.roll.dieState(), exact: true })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.session.all })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.dependencies.all })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.customCBLs.all })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.activity.all })
    // Reader Stats is derived from the same read/progress edits (#5694).
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.readerStats.all })
    // Affinity estimates refit on changed rating history (#7023).
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.affinity.all })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.issueCards.all })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.completed.pages() })
    // No shelf is reset unconditionally by a read/progress edit: the finished
    // shelf is only reset by mutation-specific callers on completion.
    expect(resetQueries).not.toHaveBeenCalled()
  })

  it('refreshes the scoped die, eligible pool and cards after a committed snooze (#6029)', async () => {
    const { client, invalidateQueries, resetQueries } = createSpiedClient()

    await invalidateRollResourcesAfterSnooze(client)

    // The die and pool reads reject on a failed refetch so the snooze hook
    // reports a failed refresh instead of a stale "success".
    expect(invalidateQueries).toHaveBeenCalledWith(
      { queryKey: queryKeys.roll.dieState(), exact: true },
      { throwOnError: true },
    )
    expect(invalidateQueries).toHaveBeenCalledWith(
      { queryKey: queryKeys.roll.eligibleIssueIdsAll() },
      { throwOnError: true },
    )
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.roll.issueCardsAll() })
    expect(resetQueries).not.toHaveBeenCalled()
  })

  it('seeds the committed die so a failed die-state refetch keeps it (#6029)', () => {
    const client = new QueryClient()

    applyCommittedRollDie(client, 8)
    expect(client.getQueryData(queryKeys.roll.dieState())).toEqual({
      die: 8,
      ladder: [2, 4, 6, 8, 10, 12, 20],
      default_die: 6,
      last_roll: null,
    })

    client.setQueryData(queryKeys.roll.dieState(), {
      die: 8,
      ladder: [2, 4, 6, 8, 10, 12, 20],
      default_die: 6,
      last_roll: { thread_id: 3 },
    })
    applyCommittedRollDie(client, 10)
    expect(client.getQueryData(queryKeys.roll.dieState())).toMatchObject({
      die: 10,
      last_roll: { thread_id: 3 },
    })

    // An off-ladder value is never published as the committed die.
    applyCommittedRollDie(client, 7)
    expect(client.getQueryData(queryKeys.roll.dieState())).toMatchObject({ die: 10 })
  })

  it('stamps the write and cancels pool reads started before it (#6029)', () => {
    const { client, cancelQueries } = createSpiedClient()
    // Pin the clock the production stamp reads, so the stamp itself is an
    // exact fixture value instead of a wall-clock lower bound.
    const writtenAt = 1_000
    vi.useFakeTimers()
    vi.setSystemTime(writtenAt)
    try {
      applyCommittedRollDie(client, 8)

      // A pool read in flight before the write could land afterwards and look
      // current; it is cancelled, so only reads started after the write count.
      expect(cancelQueries).toHaveBeenCalledWith({ queryKey: queryKeys.roll.eligibleIssueIdsAll() })
      expect(client.getQueryData<number>(queryKeys.roll.committedWriteAt())).toBe(writtenAt)

      // Only an explicitly marked pool-preserving write may reuse the snapshot.
      expect(client.getQueryData<number>(queryKeys.roll.silentRefreshAt())).toBeUndefined()
      markRollSilentRefresh(client)
      expect(client.getQueryData<number>(queryKeys.roll.silentRefreshAt())).toBe(writtenAt)
    } finally {
      vi.useRealTimers()
    }
  })

  it('limits queue movement refreshes to queue pages, the excluded shelf, and roll state', async () => {
    const { client, invalidateQueries, resetQueries } = createSpiedClient()

    await invalidateAfterQueueMovement(client)

    // Both membership lists reset: the active Queue and the excluded shelf a
    // series crosses into or out of (#3807).
    expect(resetQueries).toHaveBeenCalledTimes(2)
    expect(resetQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.queue.pages(),
    })
    expect(resetQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.excluded.pages(),
    })
    expect(invalidateQueries).toHaveBeenCalledTimes(5)
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.roll.dieState(),
      exact: true,
    })
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.roll.eligibleIssueIdsAll(),
    })
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.roll.issueCardsAll(),
    })
    // The bounded whole-queue total must not survive a membership change (#3261).
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.queue.activeCount(),
      exact: true,
    })
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.excluded.memberStatusAll(),
    })
  })



  it('refreshes Roll, Reading List, and issue-card views after a thread rename without resetting queue pages (#5264)', async () => {
    const { client, invalidateQueries, resetQueries, setQueryData } = createSpiedClient()

    await invalidateAfterThreadMetadataEdit(client)

    expect(setQueryData).not.toHaveBeenCalled()
    expect(resetQueries).not.toHaveBeenCalled()
    expect(invalidateQueries).toHaveBeenCalledTimes(6)
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.roll.eligibleIssueIdsAll(),
    })
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.roll.issueCardsAll(),
    })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.issueCards.all })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.customCBLs.all })
    // #5486: the thread page Next-issue line reads these projections.
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.dependencies.readingBoundariesAll() })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.dependencies.blockingBatchAll() })
  })

  it('refreshes queue mapping counts and roll surfaces after a mapping change (#5264)', async () => {
    const { client, invalidateQueries, resetQueries, setQueryData } = createSpiedClient()

    await invalidateAfterIssueMappingChange(client)

    expect(setQueryData).not.toHaveBeenCalled()
    expect(resetQueries).not.toHaveBeenCalled()
    expect(invalidateQueries).toHaveBeenCalledTimes(5)
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.affinity.all })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.queue.pages() })
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.roll.eligibleIssueIdsAll(),
    })
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.roll.issueCardsAll(),
    })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.issueCards.all })
  })

  it('cancels stale issue intelligence before clearing and refetching the exact owned issue (#5695)', async () => {
    const { client, cancelQueries, setQueryData, invalidateQueries } = createSpiedClient()
    const filter = { queryKey: queryKeys.comicVine.issueIntelligence(77), exact: true }

    await clearComicVineIssueIntelligence(client, 77)

    expect(cancelQueries).toHaveBeenCalledWith(filter)
    expect(setQueryData).toHaveBeenCalledWith(filter.queryKey, null)
    expect(invalidateQueries).toHaveBeenCalledWith(filter)
    expect(cancelQueries.mock.invocationCallOrder[0]).toBeLessThan(
      setQueryData.mock.invocationCallOrder[0],
    )
    expect(setQueryData.mock.invocationCallOrder[0]).toBeLessThan(
      invalidateQueries.mock.invocationCallOrder[0],
    )
  })

  it('clears each confirmed issue intelligence bucket on a series mapping commit (#5695)', async () => {
    const { client, cancelQueries, setQueryData, invalidateQueries } = createSpiedClient()

    await clearComicVineIssueIntelligenceMany(client, [77, 78])

    for (const issueId of [77, 78]) {
      const filter = { queryKey: queryKeys.comicVine.issueIntelligence(issueId), exact: true }
      expect(cancelQueries).toHaveBeenCalledWith(filter)
      expect(setQueryData).toHaveBeenCalledWith(filter.queryKey, null)
      expect(invalidateQueries).toHaveBeenCalledWith(filter)
    }
    expect(cancelQueries).toHaveBeenCalledTimes(2)
    expect(setQueryData).toHaveBeenCalledTimes(2)
    expect(invalidateQueries).toHaveBeenCalledTimes(2)
  })

  it('refreshes undo surfaces and reconciles open views while leaving session detail to its caller', async () => {
    const { client, invalidateQueries, resetQueries, setQueryData } = createSpiedClient()

    await invalidateAfterUndo(client)

    // Exact-count guards restored: two queue-movement resets and the full
    // invalidation set below. No extra key may creep into either pass.
    expect(resetQueries).toHaveBeenCalledTimes(2)
    expect(invalidateQueries).toHaveBeenCalledTimes(14)
    // The queue half is composed from the queue-movement effect, not re-implemented.
    expect(resetQueries).toHaveBeenCalledWith({ queryKey: queryKeys.queue.pages() })
    expect(resetQueries).toHaveBeenCalledWith({ queryKey: queryKeys.excluded.pages() })
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.roll.dieState(),
      exact: true,
    })
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.roll.eligibleIssueIdsAll(),
    })
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.roll.issueCardsAll(),
    })
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.queue.activeCount(),
      exact: true,
    })
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.excluded.memberStatusAll(),
    })
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.session.snapshotsAll(),
    })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.undo.all })
    // Regression (#5264): undo restores read/blocker/history state across views.
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.activity.all })
    // Undo restores reads, so reader-owned stats must not keep a fictitious streak.
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.readerStats.all })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.thread.all })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.issueCards.all })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.dependencies.all })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.customCBLs.all })
    // Undo can revert a rating correction, so affinity history must refit once.
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.affinity.all })
    const affinityCalls = invalidateQueries.mock.calls.filter(
      (call) => (call[0] as { queryKey?: readonly unknown[] } | undefined)?.queryKey?.[0] === 'affinity',
    )
    expect(affinityCalls).toHaveLength(1)

    // SAFETY: mock call args are typed as `unknown[]`; narrowing the first arg
    // to the optional queryKey shape the test then indexes is the checked invariant.
    const invalidatedKeys = invalidateQueries.mock.calls.map(
      (call) => (call[0] as { queryKey?: readonly unknown[] } | undefined)?.queryKey,
    )
    expect(invalidatedKeys.some((key) => key?.[0] === 'session' && key?.[1] === 'detail')).toBe(false)
    expect(invalidatedKeys.some((key) => key?.[0] === 'session' && key?.[1] === 'snapshots')).toBe(true)
    expect(invalidatedKeys).not.toContainEqual([...queryKeys.session.all])
    // Regression (#6026): the cache-only Last read entry holds the undone rate.
    expect(setQueryData).toHaveBeenCalledTimes(1)
    expect(setQueryData).toHaveBeenCalledWith(queryKeys.roll.lastRead(), null)
  })

  it('reconciles retained and reader-progress surfaces on resume recovery', async () => {
    const { client, setQueryData, invalidateQueries, resetQueries } = createSpiedClient()

    await invalidateAfterResumeRecovery(client)

    // Exact-count guards restored: scoped recovery set plus the reconciled
    // reader-progress surfaces; no unscoped invalidateQueries blast.
    expect(invalidateQueries).toHaveBeenCalledTimes(11)
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.roll.eligibleIssueIdsAll(),
    })
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.roll.issueCardsAll(),
    })
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.queue.pages(),
    })
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.queue.activeCount(),
      exact: true,
    })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.session.snapshotsAll() })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.activity.all })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.readerStats.all })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.dependencies.all })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.customCBLs.all })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.issueCards.all })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.thread.all })
    expect(setQueryData).not.toHaveBeenCalled()
    expect(resetQueries).toHaveBeenCalledTimes(2)
    expect(resetQueries).toHaveBeenCalledWith({ queryKey: queryKeys.completed.pages() })
    expect(resetQueries).toHaveBeenCalledWith({ queryKey: queryKeys.excluded.pages() })
  })

  describe('custom CBL cache effects', () => {
    const customCBL: CustomCBL = {
      id: 42,
      name: 'My Custom List',
      description: 'A test custom list',
      mode: 'loose',
      issue_count: 5,
      user_id: 1,
      created_at: '2026-08-03T00:00:00Z',
      updated_at: '2026-08-03T00:00:00Z',
      entries: [
        { id: 1, position: 0, issue_id: 100, thread_id: 7, series_name: 'Batman', issue_number: '#1', status: 'read', is_checkpoint: false, gate: 'none', skipped: false },
        { id: 2, position: 1, issue_id: 101, thread_id: 8, series_name: 'Superman', issue_number: '#1', status: 'unread', is_checkpoint: false, gate: 'none', skipped: false },
      ],
    }

    it('applies a created custom CBL to detail cache and invalidates list', async () => {
      const { client, setQueryData, invalidateQueries } = createSpiedClient()

      await applyCreatedCustomCBL(client, customCBL)

      expect(setQueryData).toHaveBeenCalledWith(queryKeys.customCBLs.detail(customCBL.id), customCBL)
      expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.customCBLs.list(), exact: true })
    })

    it('applies an updated custom CBL to detail cache and invalidates list', async () => {
      const { client, setQueryData, invalidateQueries } = createSpiedClient()

      await applyUpdatedCustomCBL(client, customCBL)

      expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.customCBLs.readers() })
      expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.roll.eligibleIssueIdsAll() })
      expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.roll.issueCardsAll() })
      expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.roll.dieState(), exact: true })
      expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.dependencies.all })
      // Saving a list changes the confirmed identities its CBL candidates were
      // compared with, so the candidate query must not serve the stale match set.
      expect(invalidateQueries).toHaveBeenCalledWith({
        queryKey: queryKeys.cblSources.readingListCandidates(customCBL.id),
        exact: true,
      })

      expect(setQueryData).toHaveBeenCalledWith(queryKeys.customCBLs.detail(customCBL.id), customCBL)
      expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.customCBLs.list(), exact: true })
    })

    it('removes a deleted custom CBL from detail cache and invalidates list', async () => {
      const { client, removeQueries, invalidateQueries } = createSpiedClient()

      await applyDeletedCustomCBL(client, customCBL.id)

      expect(removeQueries).toHaveBeenCalledWith({ queryKey: queryKeys.customCBLs.detail(customCBL.id), exact: true })
      expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.customCBLs.list(), exact: true })
    })
  })

  describe('session recovery cache effects', () => {
    it('invalidates all queries affected by session recovery', async () => {
      const { client, invalidateQueries } = createSpiedClient()

      await invalidateSessionRecoveryCache(client)

      expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.roll.eligibleIssueIdsAll() })
      expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.roll.issueCardsAll() })
      expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.queue.pages() })
    })
  })
})

