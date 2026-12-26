/**
 * #7512 review regressions: each case starts from an older cached pool
 * version (41) and checks the cache or observer after a real save response
 * (version 42).
 */
import { QueryClient, QueryObserver } from '@tanstack/react-query'
import { act, renderHook, waitFor } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useComicIssueActions } from '../hooks/useComicIssueActions'
import { applyRatedThreadCache } from '../query/cacheEffects'
import { queryKeys } from '../query/queryKeys'
import { issueCardsApi, type IssueCard, type IssueReadRateResponse } from '../services/issueCardsApi'
import { adaptNativeV2Rate } from '../services/adaptNativeV2Rate'
import type { EligibleIssueIdsResponse } from '../services/rollResourcesApi'
import type { ProtectedRollMutationApi } from '../services/apiTypes'
import type { RatePayload, RateResponsePayload } from '../types'
import { cast } from '../utils/cast'
import {
  ISSUE_ID,
  NEWER_READ_AT,
  OLD_POOL_VERSION,
  POOL_VERSION,
  THREAD_ID,
  clearSnoozeCookie,
  completeResponse,
  dieState,
  issueCard,
  observe,
  observeCacheOnly,
  oldDieState,
  poolFor,
  rateHook,
  unreadCard,
  unsubscribeAll,
  wrapperFor,
} from './rollHydration7512Fixtures'

function newerCachedRate(): RateResponsePayload {
  return cast<RateResponsePayload>({
    id: 9,
    title: 'Newer Comic',
    issues_remaining: 1,
    status: 'active',
    last_rating: 5,
    roll_reconciliation: {
      last_read: {
        issue_id: 99,
        issue_number: '2',
        thread_id: 9,
        thread_title: 'Newer Comic',
        read_at: NEWER_READ_AT,
        cover_url: null,
      },
    },
  })
}

beforeEach(() => {
  clearSnoozeCookie()
})

afterEach(() => {
  clearSnoozeCookie()
  vi.restoreAllMocks()
})

describe('Roll cache hydration review regressions (#7512)', () => {
  it('re-rating an old comic keeps the newer last-read record in the browser', async () => {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const newerRate = newerCachedRate()
    const lastRead = observeCacheOnly(client, queryKeys.roll.lastRead(), newerRate)
    const oldReadAt = '2024-01-01T00:00:00Z'
    const oldCard: IssueCard = { ...issueCard, read_at: oldReadAt, rating: 3 }
    const observed = {
      eligible: observe(client, queryKeys.roll.eligibleIssueIdsAll(), poolFor(OLD_POOL_VERSION), poolFor(POOL_VERSION)),
      dieState: observe(client, queryKeys.roll.dieState(), oldDieState, dieState),
      issueCards: observe(client, queryKeys.issueCards.list([ISSUE_ID]), [unreadCard], [oldCard]),
      rollCards: observe(client, queryKeys.roll.issueCards([ISSUE_ID]), { items: [unreadCard] }, { items: [oldCard] }),
    }
    const response = cast<IssueReadRateResponse>({
      die_after: null,
      die_state: dieState,
      pool_version: POOL_VERSION,
      final_rating: 3,
      issue: oldCard,
      rating_event_created: true,
      read_event_created: false,
      replayed: false,
      thread: {
        thread_id: THREAD_ID,
        issues_remaining: 2,
        status: 'active',
        last_rating: 3,
        reading_progress: '5/12',
        next_unread_issue_id: 32,
      },
    })
    vi.spyOn(issueCardsApi, 'patchIssue').mockResolvedValue(response)
    const { result } = renderHook(() => useComicIssueActions(ISSUE_ID), {
      wrapper: wrapperFor(client),
    })

    await act(async () => {
      await result.current.updateRating(3)
    })

    expect(observed.eligible.queryFn).toHaveBeenCalledTimes(1)
    expect(observed.dieState.queryFn).not.toHaveBeenCalled()
    expect(observed.issueCards.queryFn).not.toHaveBeenCalled()
    expect(observed.rollCards.queryFn).not.toHaveBeenCalled()
    const cached = client.getQueryData<RateResponsePayload>(queryKeys.roll.lastRead())
    expect(cached?.roll_reconciliation?.last_read?.issue_id).toBe(99)
    expect(cached?.roll_reconciliation?.last_read?.read_at).toBe(NEWER_READ_AT)
    expect(client.getQueryData(queryKeys.issueCards.list([ISSUE_ID]))).toEqual([oldCard])
    lastRead.unsubscribe()
    unsubscribeAll(observed)
  })

  it('keeps the newer cached last read when an out-of-order response carries an older record', async () => {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const newerRate = newerCachedRate()
    const lastRead = observeCacheOnly(client, queryKeys.roll.lastRead(), newerRate)
    const eligible = observe(
      client,
      queryKeys.roll.eligibleIssueIdsAll(),
      poolFor(OLD_POOL_VERSION),
      poolFor(POOL_VERSION),
    )
    const olderReadAt = '2024-01-01T00:00:00Z'
    const olderNative = cast<IssueReadRateResponse>({
      ...completeResponse(3),
      issue: { ...issueCard, read_at: olderReadAt, rating: 3 },
      last_read: {
        issue_id: ISSUE_ID,
        issue_number: '5',
        thread_id: THREAD_ID,
        thread_title: 'Saga',
        read_at: olderReadAt,
        cover_url: null,
      },
    })

    await applyRatedThreadCache(client, adaptNativeV2Rate(olderNative))

    expect(eligible.queryFn).toHaveBeenCalledTimes(1)
    const cached = client.getQueryData<RateResponsePayload>(queryKeys.roll.lastRead())
    expect(cached?.roll_reconciliation?.last_read?.issue_id).toBe(99)
    expect(cached?.roll_reconciliation?.last_read?.read_at).toBe(NEWER_READ_AT)
    lastRead.unsubscribe()
    eligible.unsubscribe()
  })

  it('refetches the pool when a retry reuses a pool fetched before the latest committed write', async () => {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const eligibleKey = queryKeys.roll.eligibleIssueIdsAll()
    let served = poolFor(OLD_POOL_VERSION)
    const eligibleFn = vi.fn(async () => served)
    const eligibleObserver = new QueryObserver(client, {
      queryKey: eligibleKey,
      queryFn: eligibleFn,
      staleTime: Infinity,
    })
    const unsubscribe = eligibleObserver.subscribe(() => undefined)
    const rateResponse = adaptNativeV2Rate(completeResponse())
    const payload: RatePayload = { thread_id: THREAD_ID, rating: 4, issue_id: ISSUE_ID, source: 'roll_offer' }
    const rate = vi.fn<ProtectedRollMutationApi['rate']>()
      .mockRejectedValueOnce(new Error('response lost'))
      .mockResolvedValueOnce(rateResponse)
    const { result } = rateHook(client, rate)

    await act(async () => {
      await expect(result.current.mutate(payload)).rejects.toThrow('response lost')
    })
    // Another path refreshed the pool while the first response was lost.
    served = poolFor(POOL_VERSION)
    await client.refetchQueries({ queryKey: eligibleKey })
    expect(client.getQueryData<EligibleIssueIdsResponse>(eligibleKey)?.pool_version).toBe(POOL_VERSION)
    eligibleFn.mockClear()

    // The retry commits after the pool refresh: pin the clock so the
    // committed-write stamp lands strictly after the refetched data stamp.
    const poolDataUpdatedAt = client.getQueryState(eligibleKey)?.dataUpdatedAt ?? 0
    vi.useFakeTimers()
    vi.setSystemTime(poolDataUpdatedAt + 10)
    try {
      await act(async () => {
        await expect(result.current.mutate(payload)).resolves.toMatchObject({ refreshed: true })
      })
    } finally {
      vi.useRealTimers()
    }

    expect(eligibleFn).toHaveBeenCalledTimes(1)
    const committedWriteAt = client.getQueryData<number>(queryKeys.roll.committedWriteAt()) ?? 0
    const state = client.getQueryState(eligibleKey)
    expect(committedWriteAt).toBeGreaterThan(0)
    expect(state?.dataUpdatedAt ?? 0).toBeGreaterThanOrEqual(committedWriteAt)
    expect(client.getQueryData<EligibleIssueIdsResponse>(eligibleKey)?.pool_version).toBe(POOL_VERSION)
    unsubscribe()
  })

  it('restarts a card list that was still loading when the save landed', async () => {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const listKey = queryKeys.issueCards.list([ISSUE_ID])
    // The first load never settles: the save lands while it is still in
    // flight, so the restarted list is the only one that can supply data.
    const firstLoad = new Promise<IssueCard[]>(() => undefined)
    const listFn = vi.fn<() => Promise<IssueCard[]>>()
      .mockReturnValueOnce(firstLoad)
      .mockResolvedValue([issueCard])
    const cardObserver = new QueryObserver(client, {
      queryKey: listKey,
      queryFn: listFn,
    })
    const unsubscribeCard = cardObserver.subscribe(() => undefined)
    expect(listFn).toHaveBeenCalledTimes(1)

    const eligible = observe(
      client,
      queryKeys.roll.eligibleIssueIdsAll(),
      poolFor(OLD_POOL_VERSION),
      poolFor(POOL_VERSION),
    )
    vi.spyOn(issueCardsApi, 'patchIssue').mockResolvedValue(completeResponse())
    const { result } = renderHook(() => useComicIssueActions(ISSUE_ID), {
      wrapper: wrapperFor(client),
    })

    await act(async () => {
      await result.current.markReadAndRate(4)
    })

    await waitFor(() => {
      expect(cardObserver.getCurrentResult().data).toEqual([issueCard])
    })
    expect(listFn).toHaveBeenCalledTimes(2)
    expect(eligible.queryFn).toHaveBeenCalledTimes(1)
    expect(cardObserver.getCurrentResult().status).toBe('success')
    unsubscribeCard()
    eligible.unsubscribe()
  })
})
