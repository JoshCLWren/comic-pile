import { describe, expect, it, vi } from 'vitest'
import { QueryClient } from '@tanstack/react-query'
import { applyIssueCardMutation, applyRatedThreadCache, invalidateAfterReadingGraphRepair, invalidateAfterUndo, invalidateComicVineHydrationProjections } from '../query/cacheEffects'
import {
  invalidateAfterBulkReadCommit,
  invalidateAfterMappingRecovery,
  invalidateAfterRecoveryUndo,
} from '../query/recoveryCacheEffects'
import { queryKeys } from '../query/queryKeys'
import type { Thread } from '../types'

function spiedClient() {
  const client = new QueryClient()
  return {
    client,
    cancelQueries: vi.spyOn(client, 'cancelQueries').mockResolvedValue(),
    invalidateQueries: vi.spyOn(client, 'invalidateQueries').mockResolvedValue(),
    resetQueries: vi.spyOn(client, 'resetQueries').mockResolvedValue(),
    setQueryData: vi.spyOn(client, 'setQueryData'),
  }
}

describe('recovery cache effects (#6159)', () => {
  it('reconciles Roll, Queue, list reader and History after a mapping change', async () => {
    const { client, invalidateQueries, resetQueries } = spiedClient()

    await invalidateAfterMappingRecovery(client)

    for (const key of [
      queryKeys.roll.eligibleIssueIdsAll(),
      queryKeys.roll.issueCardsAll(),
      queryKeys.roll.dieState(),
      queryKeys.roll.lastRead(),
      queryKeys.queue.all,
      queryKeys.customCBLs.all,
      queryKeys.activity.all,
      queryKeys.readerStats.all,
      queryKeys.issueCards.all,
      queryKeys.thread.all,
      queryKeys.dependencies.all,
      queryKeys.readerContext.all,
      queryKeys.session.all,
      queryKeys.completed.pages(),
      queryKeys.creators.showcase(),
    ]) {
      expect(invalidateQueries).toHaveBeenCalledWith(
        expect.objectContaining({ queryKey: key }),
      )
    }
    // Mapping changes membership/health, not Queue order: keep cursors intact.
    expect(resetQueries).not.toHaveBeenCalled()
    // Every invalidation is a shared prefix, never a per-row issue/thread key.
    const keys = invalidateQueries.mock.calls.map(([filters]) => filters?.queryKey)
    expect(keys.every((key) => key === undefined || key.length <= 2)).toBe(true)
  })

  it('reconciles reactivated series and reader context on a committed undo', async () => {
    const { client, invalidateQueries, resetQueries, setQueryData } = spiedClient()

    await invalidateAfterRecoveryUndo(client)

    expect(setQueryData).toHaveBeenCalledWith(queryKeys.roll.lastRead(), null)
    expect(resetQueries).toHaveBeenCalledWith({ queryKey: queryKeys.queue.pages() })
    expect(resetQueries).toHaveBeenCalledWith({ queryKey: queryKeys.excluded.pages() })
    for (const key of [
      queryKeys.roll.dieState(),
      queryKeys.roll.eligibleIssueIdsAll(),
      queryKeys.roll.issueCardsAll(),
      queryKeys.session.snapshotsAll(),
      queryKeys.undo.all,
      queryKeys.activity.all,
      queryKeys.readerStats.all,
      queryKeys.thread.all,
      queryKeys.issueCards.all,
      queryKeys.dependencies.all,
      queryKeys.customCBLs.all,
      queryKeys.completed.pages(),
      queryKeys.readerContext.all,
    ]) {
      expect(invalidateQueries).toHaveBeenCalledWith(
        expect.objectContaining({ queryKey: key }),
      )
    }
  })

  it('reconciles a committed bulk read through the canonical edit pass', async () => {
    const { client, invalidateQueries } = spiedClient()

    await invalidateAfterBulkReadCommit(client, 42)

    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.thread.issuePages(42),
    })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.queue.all })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.activity.all })
  })

  it('reconciles every reader surface after a direct alias/read correction', async () => {
    const { client, invalidateQueries } = spiedClient()
    const response = {
      die_after: null,
      final_rating: null,
      issue: {
        issue_id: 12,
        thread_id: 7,
        issue_number: '12',
        status: 'read',
        read_at: '2026-08-03T10:00:00Z',
        rating: null,
        has_confirmed_identity: false,
        mapping_state: 'none',
        comicvine_issue_id: null,
        cover_image_url: null,
        thread_title: 'Mister Miracle',
      },
      rating_event_created: false,
      read_event_created: true,
      replayed: false,
      thread: {
        thread_id: 7,
        issues_remaining: 3,
        status: 'active',
        last_rating: null,
        reading_progress: '9/12',
        next_unread_issue_id: 13,
      },
    } satisfies Parameters<typeof applyIssueCardMutation>[1]

    await applyIssueCardMutation(client, response)

    // Alias/read corrections share the direct-issue path, so the same
    // reader-progress pass must reach Roll, Queue, list/plan readers and
    // History without a per-issue request.
    for (const key of [
      queryKeys.queue.all,
      queryKeys.customCBLs.all,
      queryKeys.activity.all,
      queryKeys.readerContext.all,
      queryKeys.completed.pages(),
    ]) {
      expect(invalidateQueries).toHaveBeenCalledWith(
        expect.objectContaining({ queryKey: key }),
      )
    }
  })

  it('leaves mapping recovery prefixes invalidated so a reload refetches them', async () => {
    const client = new QueryClient()
    const invalidated = [
      queryKeys.activity.all,
      queryKeys.customCBLs.readers(),
      queryKeys.queue.pages(),
      queryKeys.creators.showcase(),
    ]
    for (const queryKey of invalidated) client.setQueryData(queryKey, {})

    await invalidateAfterMappingRecovery(client)

    for (const queryKey of invalidated) {
      expect(client.getQueryState(queryKey)?.isInvalidated).toBe(true)
    }
  })

  it('leaves recovery prefixes invalidated so a retry or reload refetches once', async () => {
    const client = new QueryClient()
    const invalidated = [
      queryKeys.activity.all,
      queryKeys.customCBLs.readers(),
      queryKeys.readerContext.all,
      queryKeys.completed.pages(),
    ]
    for (const queryKey of [...invalidated, queryKeys.queue.pages()]) {
      client.setQueryData(queryKey, {})
    }

    await invalidateAfterRecoveryUndo(client)

    // The paginated Queue is reset, so a reload starts a fresh first page
    // instead of replaying pre-undo cursors.
    expect(client.getQueryData(queryKeys.queue.pages())).toBeUndefined()
    for (const queryKey of invalidated) {
      expect(client.getQueryState(queryKey)?.isInvalidated).toBe(true)
    }
  })
})

describe('creator showcase cache coherence (#6267)', () => {
  it('invalidates the ambient showcase when an exact cover hydration repairs projections', async () => {
    const client = new QueryClient()
    client.setQueryData(queryKeys.creators.showcase(), { scenes: [], fallback: { issues: [] } })

    await invalidateComicVineHydrationProjections(client)

    expect(client.getQueryState(queryKeys.creators.showcase())?.isInvalidated).toBe(true)
  })
})

describe('reading graph repair cache effects', () => {
  it('refreshes the authoritative graph and Roll eligibility after a repair', async () => {
    const { client, invalidateQueries } = spiedClient()

    await invalidateAfterReadingGraphRepair(client)

    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.readingGraph.all,
    })
    // Roll's compact graph health and pool both come from this projection;
    // keeping it invalidated is what lets the repair card disappear honestly.
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.roll.eligibleIssueIdsAll(),
    })
  })
})

function queryKeyOf(value: unknown): readonly unknown[] | undefined {
  if (value === null || value === undefined || !(value instanceof Object) || !('queryKey' in value)) return undefined
  const key = value.queryKey
  return Array.isArray(key) ? key : undefined
}

function createPendingAffinityClient() {
  const spies = spiedClient()
  spies.invalidateQueries.mockImplementation((filters: unknown) => {
    const queryKey = queryKeyOf(filters)
    if (queryKey?.[0] === 'affinity') {
      return new Promise<void>(() => {})
    }
    return Promise.resolve()
  })
  return spies
}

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

describe('affinity refresh non-blocking', () => {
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
      read_event_created: true,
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
        (call) => queryKeyOf(call[0])?.[0] === 'affinity',
      )
      expect(affinityCalls, label).toHaveLength(1)
    }
  })
})

describe('creator analytics after a Roll rating (#7630)', () => {
  it('invalidates every creator query so a saved rating cannot stay stale', async () => {
    const { client, invalidateQueries } = spiedClient()

    await applyRatedThreadCache(client, { ...thread, last_rating: 4 })

    for (const key of [queryKeys.creator.all, queryKeys.creators.all]) {
      expect(invalidateQueries).toHaveBeenCalledWith(
        expect.objectContaining({ queryKey: key }),
      )
    }
  })
})
