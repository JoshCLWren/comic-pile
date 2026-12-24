/**
 * #7512 — rating save and mark read hydrate the query cache from the mutation
 * response instead of refetching the resources the response already carries.
 *
 * Each test mounts active observers for the affected keys. Their query
 * functions count follow-up GETs: a complete response must leave every count
 * at zero, while a partial response must still fall back to invalidation.
 */
import { type ReactNode } from 'react'
import { QueryClient, QueryClientProvider, QueryObserver } from '@tanstack/react-query'
import { act, renderHook } from '../test/renderWithQueryClient'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { useComicIssueActions } from '../hooks/useComicIssueActions'
import { useRate } from '../hooks/useRate'
import { applyRatedThreadCache } from '../query/cacheEffects'
import { applyCommittedRollDie, invalidateRollResourcesAfterSnooze } from '../query/rollCacheEffects'
import { queryKeys } from '../query/queryKeys'
import { issueCardsApi, type IssueReadRateResponse } from '../services/issueCardsApi'
import { adaptNativeV2Rate } from '../services/adaptNativeV2Rate'
import type { EligibleIssueIdsResponse } from '../services/rollResourcesApi'
import type { CacheEffectsApi, ProtectedRollMutationApi } from '../services/apiTypes'
import type { RatePayload, RateResponsePayload } from '../types'
import { cast } from '../utils/cast'

const ISSUE_ID = 31
const THREAD_ID = 7
const POOL_VERSION = 42
const READ_AT = '2026-12-24T05:00:00Z'

const issueCard = {
  issue_id: ISSUE_ID,
  issue_number: '5',
  thread_id: THREAD_ID,
  thread_title: 'Saga',
  status: 'read',
  rating: 4,
  read_at: READ_AT,
  has_confirmed_identity: false,
  mapping_state: 'none',
  comicvine_issue_id: null,
  cover_image_url: null,
}

const dieState = {
  die: 8,
  ladder: [2, 4, 6, 8, 10, 12, 20],
  default_die: 6,
  last_roll: null,
}

const eligiblePool: EligibleIssueIdsResponse = {
  die: 8,
  issue_ids: [ISSUE_ID],
  thread_ids: [THREAD_ID],
  pool_reason: 'ready',
  graph_status: 'ok',
  pool_version: POOL_VERSION,
  face_plan: {
    die: 8,
    comic_count: 1,
    requires_roll: false,
    resolving_faces: [1],
    faces: [{ number: 1, kind: 'comic', thread_id: THREAD_ID, issue_id: ISSUE_ID }],
  },
}

function completeResponse(): IssueReadRateResponse {
  return cast<IssueReadRateResponse>({
    die_after: 8,
    die_state: dieState,
    pool_version: POOL_VERSION,
    final_rating: 4,
    issue: issueCard,
    last_read: {
      issue_id: ISSUE_ID,
      issue_number: '5',
      thread_id: THREAD_ID,
      thread_title: 'Saga',
      read_at: READ_AT,
      cover_url: null,
    },
    rating_event_created: true,
    read_event_created: true,
    replayed: false,
    thread: {
      thread_id: THREAD_ID,
      issues_remaining: 2,
      status: 'active',
      last_rating: 4,
      reading_progress: '5/12',
      next_unread_issue_id: 32,
    },
  })
}

function wrapperFor(client: QueryClient) {
  return function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
}

/** Observe one key whose settled cache holds `data`; count any refetch. */
function observe<T>(client: QueryClient, queryKey: readonly unknown[], data: T) {
  client.setQueryData(queryKey, data)
  const queryFn = vi.fn(async () => data)
  const observer = new QueryObserver(client, {
    queryKey,
    queryFn,
    staleTime: Infinity,
  })
  const unsubscribe = observer.subscribe(() => undefined)
  return { queryFn, unsubscribe }
}

function observeAffectedKeys(client: QueryClient) {
  return {
    dieState: observe(client, queryKeys.roll.dieState(), dieState),
    issueCards: observe(client, queryKeys.issueCards.list([ISSUE_ID]), [issueCard]),
    rollCards: observe(client, queryKeys.roll.issueCards([ISSUE_ID]), { items: [issueCard] }),
    lastRead: observe(client, queryKeys.roll.lastRead(), null),
    eligible: observe(client, queryKeys.roll.eligibleIssueIdsAll(), eligiblePool),
  }
}

function expectNoFollowUpReads(observed: ReturnType<typeof observeAffectedKeys>) {
  expect(observed.dieState.queryFn).not.toHaveBeenCalled()
  expect(observed.issueCards.queryFn).not.toHaveBeenCalled()
  expect(observed.rollCards.queryFn).not.toHaveBeenCalled()
  expect(observed.lastRead.queryFn).not.toHaveBeenCalled()
  expect(observed.eligible.queryFn).not.toHaveBeenCalled()
}

afterEach(() => {
  vi.restoreAllMocks()
})

describe('issue read/rate response hydration (#7512)', () => {
  it('mark read hydrates die state, the issue card, last read and keeps a current pool without follow-up GETs', async () => {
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
    expectNoFollowUpReads(observed)
    expect(client.getQueryData(queryKeys.roll.dieState())).toEqual(dieState)
    expect(client.getQueryData(queryKeys.issueCards.list([ISSUE_ID]))).toEqual([issueCard])
    expect(client.getQueryData(queryKeys.roll.issueCards([ISSUE_ID]))).toEqual({ items: [issueCard] })
    const cachedRate = client.getQueryData<RateResponsePayload>(queryKeys.roll.lastRead())
    expect(cachedRate?.roll_reconciliation?.last_read?.issue_id).toBe(ISSUE_ID)
    expect(cachedRate?.roll_reconciliation?.last_read?.read_at).toBe(READ_AT)
    expect(cachedRate?.last_rating).toBe(4)
    expect(client.getQueryData(queryKeys.roll.eligibleIssueIdsAll())).toEqual(eligiblePool)
    observed.dieState.unsubscribe()
    observed.issueCards.unsubscribe()
    observed.rollCards.unsubscribe()
    observed.lastRead.unsubscribe()
    observed.eligible.unsubscribe()
  })

  it('Roll rating save hydrates the scoped Roll resources without follow-up GETs', async () => {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const observed = observeAffectedKeys(client)
    const rateResponse = adaptNativeV2Rate(completeResponse())
    const rate = vi.fn<ProtectedRollMutationApi['rate']>().mockResolvedValue(rateResponse)
    const protectedApi: ProtectedRollMutationApi = { rate, snooze: vi.fn() }
    const cacheEffects = {
      applyRatedThreadCache: vi.fn(applyRatedThreadCache),
      applyCommittedRollDie: vi.fn(applyCommittedRollDie),
      invalidateRollResourcesAfterSnooze,
    } satisfies CacheEffectsApi
    const { result } = renderHook(
      () => useRate({ protectedApi, cacheEffects, queryClientInstance: client }),
      { wrapper: wrapperFor(client) },
    )

    await act(async () => {
      const payload: RatePayload = { thread_id: THREAD_ID, rating: 4, issue_id: ISSUE_ID, source: 'roll_offer' }
      await expect(result.current.mutate(payload)).resolves.toMatchObject({ refreshed: true })
    })

    expect(rate).toHaveBeenCalledTimes(1)
    expectNoFollowUpReads(observed)
    expect(client.getQueryData(queryKeys.roll.dieState())).toEqual(dieState)
    expect(client.getQueryData(queryKeys.roll.issueCards([ISSUE_ID]))).toEqual({ items: [issueCard] })
    const cachedRate = client.getQueryData<RateResponsePayload>(queryKeys.roll.lastRead())
    expect(cachedRate?.roll_reconciliation?.last_read?.read_at).toBe(READ_AT)
    observed.dieState.unsubscribe()
    observed.issueCards.unsubscribe()
    observed.rollCards.unsubscribe()
    observed.lastRead.unsubscribe()
    observed.eligible.unsubscribe()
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
    observed.dieState.unsubscribe()
    observed.issueCards.unsubscribe()
    observed.rollCards.unsubscribe()
    observed.lastRead.unsubscribe()
    observed.eligible.unsubscribe()
  })
})
