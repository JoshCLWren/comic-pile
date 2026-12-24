/**
 * #7512 — rating save and mark read hydrate the query cache from the mutation
 * response instead of refetching the resources the response already carries.
 *
 * Every case starts from an older cached pool version, as a real save does.
 * Observations count follow-up GETs: the hydrated keys stay at zero, while a
 * changed pool version, a retry or a partial response still reads the pool.
 */
import { QueryClient, QueryObserver } from '@tanstack/react-query'
import { act, renderHook } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useComicIssueActions } from '../hooks/useComicIssueActions'
import { queryKeys } from '../query/queryKeys'
import { readRollSnoozes } from '../services/api-roll'
import { issueCardsApi, type IssueCard, type IssueReadRateResponse } from '../services/issueCardsApi'
import { adaptNativeV2Rate } from '../services/adaptNativeV2Rate'
import type { EligibleIssueIdsResponse } from '../services/rollResourcesApi'
import type { ProtectedRollMutationApi } from '../services/apiTypes'
import type { RatePayload, RateResponsePayload } from '../types'
import { cast } from '../utils/cast'
import {
  ISSUE_ID,
  OTHER_ISSUE_ID,
  OTHER_THREAD_ID,
  OLD_POOL_VERSION,
  POOL_VERSION,
  READ_AT,
  THREAD_ID,
  clearSnoozeCookie,
  completeResponse,
  dieState,
  issueCard,
  observe,
  observeAffectedKeys,
  oldDieState,
  poolFor,
  rateHook,
  unreadCard,
  unsubscribeAll,
  wrapperFor,
} from '../test/rollHydration7512Fixtures'

beforeEach(() => {
  clearSnoozeCookie()
})

afterEach(() => {
  clearSnoozeCookie()
  vi.restoreAllMocks()
})

describe('issue read/rate response hydration (#7512)', () => {
  it('mark read hydrates die state, the issue card and last read; only the changed pool version reads again', async () => {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const observed = observeAffectedKeys(client)
    const response = completeResponse()
    const patch = vi.spyOn(issueCardsApi, 'patchIssue').mockResolvedValue(response)
    const { result } = renderHook(() => useComicIssueActions(ISSUE_ID), {
      wrapper: wrapperFor(client),
    })

    await act(async () => {
      await result.current.markReadAndRate(4)
    })

    expect(patch).toHaveBeenCalledTimes(1)
    expect(observed.dieState.queryFn).not.toHaveBeenCalled()
    expect(observed.issueCards.queryFn).not.toHaveBeenCalled()
    expect(observed.rollCards.queryFn).not.toHaveBeenCalled()
    expect(observed.lastRead.queryFn).not.toHaveBeenCalled()
    expect(observed.eligible.queryFn).toHaveBeenCalledTimes(1)
    expect(client.getQueryData(queryKeys.roll.dieState())).toEqual(dieState)
    expect(client.getQueryData(queryKeys.issueCards.list([ISSUE_ID]))).toEqual([issueCard])
    expect(client.getQueryData(queryKeys.roll.issueCards([ISSUE_ID]))).toEqual({ items: [issueCard] })
    const cachedRate = client.getQueryData<RateResponsePayload>(queryKeys.roll.lastRead())
    expect(cachedRate?.roll_reconciliation?.last_read?.issue_id).toBe(ISSUE_ID)
    expect(cachedRate?.roll_reconciliation?.last_read?.read_at).toBe(READ_AT)
    expect(cachedRate?.last_rating).toBe(4)
    expect(client.getQueryData(queryKeys.roll.eligibleIssueIdsAll())).toEqual(poolFor(POOL_VERSION))
    unsubscribeAll(observed)
  })

  it('Roll rating save hydrates the scoped Roll resources; only the changed pool version reads again', async () => {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const observed = observeAffectedKeys(client)
    const rateResponse = adaptNativeV2Rate(completeResponse())
    const rate = vi.fn<ProtectedRollMutationApi['rate']>().mockResolvedValue(rateResponse)
    const { result } = rateHook(client, rate)

    await act(async () => {
      const payload: RatePayload = { thread_id: THREAD_ID, rating: 4, issue_id: ISSUE_ID, source: 'roll_offer' }
      await expect(result.current.mutate(payload)).resolves.toMatchObject({ refreshed: true })
    })

    expect(rate).toHaveBeenCalledTimes(1)
    expect(observed.dieState.queryFn).not.toHaveBeenCalled()
    expect(observed.issueCards.queryFn).not.toHaveBeenCalled()
    expect(observed.rollCards.queryFn).not.toHaveBeenCalled()
    expect(observed.lastRead.queryFn).not.toHaveBeenCalled()
    expect(observed.eligible.queryFn).toHaveBeenCalledTimes(1)
    expect(client.getQueryData(queryKeys.roll.dieState())).toEqual(dieState)
    expect(client.getQueryData(queryKeys.roll.issueCards([ISSUE_ID]))).toEqual({ items: [issueCard] })
    const cachedRate = client.getQueryData<RateResponsePayload>(queryKeys.roll.lastRead())
    expect(cachedRate?.roll_reconciliation?.last_read?.read_at).toBe(READ_AT)
    expect(client.getQueryData(queryKeys.roll.eligibleIssueIdsAll())).toEqual(poolFor(POOL_VERSION))
    unsubscribeAll(observed)
  })

  it('writes a low-rating snooze before the pool refresh so the snoozed series leaves the pool', async () => {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const eligibleKey = queryKeys.roll.eligibleIssueIdsAll()
    client.setQueryData(eligibleKey, poolFor(OLD_POOL_VERSION, [
      [THREAD_ID, ISSUE_ID],
      [OTHER_THREAD_ID, OTHER_ISSUE_ID],
    ]))
    const eligibleFn = vi.fn(async () => {
      const snoozes = readRollSnoozes()
      const pairs: Array<[number, number]> = [
        [THREAD_ID, ISSUE_ID],
        [OTHER_THREAD_ID, OTHER_ISSUE_ID],
      ]
      return poolFor(POOL_VERSION, pairs.filter(([threadId]) => !snoozes.includes(threadId)))
    })
    const eligibleObserver = new QueryObserver(client, {
      queryKey: eligibleKey,
      queryFn: eligibleFn,
      staleTime: Infinity,
    })
    const unsubscribeEligible = eligibleObserver.subscribe(() => undefined)
    const other = {
      dieState: observe(client, queryKeys.roll.dieState(), oldDieState, dieState),
      issueCards: observe(client, queryKeys.issueCards.list([ISSUE_ID]), [unreadCard], [issueCard]),
      rollCards: observe(client, queryKeys.roll.issueCards([ISSUE_ID]), { items: [unreadCard] }, { items: [issueCard] }),
      lastRead: observe(client, queryKeys.roll.lastRead(), null),
    }
    const rateResponse = adaptNativeV2Rate(completeResponse(0.5))
    const rate = vi.fn<ProtectedRollMutationApi['rate']>().mockResolvedValue(rateResponse)
    const { result } = rateHook(client, rate)

    await act(async () => {
      const payload: RatePayload = {
        thread_id: THREAD_ID,
        rating: 0.5,
        issue_id: ISSUE_ID,
        source: 'roll_offer',
      }
      await expect(result.current.mutate(payload)).resolves.toMatchObject({ refreshed: true })
    })

    expect(readRollSnoozes()).toContain(THREAD_ID)
    expect(eligibleFn).toHaveBeenCalledTimes(1)
    expect(other.dieState.queryFn).not.toHaveBeenCalled()
    expect(other.issueCards.queryFn).not.toHaveBeenCalled()
    expect(other.rollCards.queryFn).not.toHaveBeenCalled()
    expect(other.lastRead.queryFn).not.toHaveBeenCalled()
    const pool = client.getQueryData<EligibleIssueIdsResponse>(eligibleKey)
    expect(pool?.thread_ids).toEqual([OTHER_THREAD_ID])
    expect(pool?.issue_ids).toEqual([OTHER_ISSUE_ID])
    expect(pool?.pool_version).toBe(POOL_VERSION)
    unsubscribeEligible()
    unsubscribeAll(other)
  })

  it('falls back to invalidation when the response omits the new resources', async () => {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const observed = observeAffectedKeys(client)
    const partial = cast<IssueReadRateResponse>({
      die_after: null,
      final_rating: 4,
      issue: { ...issueCard, read_at: null, status: 'unread', rating: null },
      rating_event_created: true,
      read_event_created: false,
      replayed: false,
      thread: {
        thread_id: THREAD_ID,
        issues_remaining: 2,
        status: 'active',
        last_rating: 4,
        reading_progress: '5/12',
        next_unread_issue_id: ISSUE_ID,
      },
    })
    vi.spyOn(issueCardsApi, 'patchIssue').mockResolvedValue(partial)
    const { result } = renderHook(() => useComicIssueActions(ISSUE_ID), {
      wrapper: wrapperFor(client),
    })

    await act(async () => {
      await result.current.updateRating(4)
    })

    expect(observed.dieState.queryFn).toHaveBeenCalled()
    expect(observed.eligible.queryFn).toHaveBeenCalled()
    expect(observed.lastRead.queryFn).toHaveBeenCalled()
    expect(observed.issueCards.queryFn).not.toHaveBeenCalled()
    unsubscribeAll(observed)
  })
})
