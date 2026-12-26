import { type ReactNode } from 'react'
import { QueryClient, QueryClientProvider, QueryObserver, skipToken } from '@tanstack/react-query'
import { renderHook } from '../test/renderWithQueryClient'
import { vi } from 'vitest'
import { applyRatedThreadCache } from '../query/cacheEffects'
import { applyCommittedRollDie, invalidateRollResourcesAfterSnooze } from '../query/rollCacheEffects'
import { queryKeys } from '../query/queryKeys'
import { type IssueCard, type IssueReadRateResponse } from '../services/issueCardsApi'
import type { EligibleIssueIdsResponse } from '../services/rollResourcesApi'
import type { CacheEffectsApi, ProtectedRollMutationApi } from '../services/apiTypes'
import { useRate } from '../hooks/useRate'
import { cast } from '../utils/cast'

export const ISSUE_ID = 31
export const THREAD_ID = 7
export const OTHER_THREAD_ID = 8
export const OTHER_ISSUE_ID = 41
export const OLD_POOL_VERSION = 41
export const POOL_VERSION = 42
export const READ_AT = '2026-12-24T05:00:00Z'
export const NEWER_READ_AT = '2026-12-24T05:00:00Z'

export const issueCard: IssueCard = {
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

export const unreadCard: IssueCard = {
  ...issueCard,
  status: 'unread',
  rating: null,
  read_at: null,
}

export const dieState = {
  die: 8,
  ladder: [2, 4, 6, 8, 10, 12, 20],
  default_die: 6,
  last_roll: null,
}

export const oldDieState = { ...dieState, die: 6 }

export function poolFor(
  version: number,
  pairs: Array<[threadId: number, issueId: number]> = [[THREAD_ID, ISSUE_ID]],
): EligibleIssueIdsResponse {
  return {
    die: dieState.die,
    issue_ids: pairs.map(([, issueId]) => issueId),
    thread_ids: pairs.map(([threadId]) => threadId),
    pool_reason: 'ready',
    graph_status: 'ok',
    pool_version: version,
    face_plan: {
      die: dieState.die,
      comic_count: pairs.length,
      requires_roll: pairs.length >= 2,
      resolving_faces: pairs.map((_, index) => index + 1),
      faces: pairs.map(([threadId, issueId], index) => ({
        number: index + 1,
        kind: 'comic',
        thread_id: threadId,
        issue_id: issueId,
      })),
    },
  }
}

export function completeResponse(rating = 4): IssueReadRateResponse {
  const card: IssueCard = { ...issueCard, rating }
  return cast<IssueReadRateResponse>({
    die_after: dieState.die,
    die_state: dieState,
    pool_version: POOL_VERSION,
    final_rating: rating,
    issue: card,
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
      last_rating: rating,
      reading_progress: '5/12',
      next_unread_issue_id: 32,
    },
  })
}

export function wrapperFor(client: QueryClient) {
  return function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
}

/** Observe one key whose settled cache holds `initial`; count any refetch. */
export function observe<T>(
  client: QueryClient,
  queryKey: readonly unknown[],
  initial: T,
  refreshed: T = initial,
) {
  client.setQueryData(queryKey, initial)
  const queryFn = vi.fn(async () => refreshed)
  const observer = new QueryObserver(client, {
    queryKey,
    queryFn,
    staleTime: Infinity,
  })
  const unsubscribe = observer.subscribe(() => undefined)
  return { queryFn, unsubscribe, observer }
}

/** Cache-only observation, matching the production last-read query. */
export function observeCacheOnly<T>(client: QueryClient, queryKey: readonly unknown[], initial: T) {
  client.setQueryData(queryKey, initial)
  const observer = new QueryObserver(client, {
    queryKey,
    queryFn: skipToken,
  })
  const unsubscribe = observer.subscribe(() => undefined)
  return { unsubscribe, observer }
}

export function observeAffectedKeys(client: QueryClient) {
  return {
    dieState: observe(client, queryKeys.roll.dieState(), oldDieState, dieState),
    issueCards: observe(client, queryKeys.issueCards.list([ISSUE_ID]), [unreadCard], [issueCard]),
    rollCards: observe(client, queryKeys.roll.issueCards([ISSUE_ID]), { items: [unreadCard] }, { items: [issueCard] }),
    lastRead: observe(client, queryKeys.roll.lastRead(), null),
    eligible: observe(
      client,
      queryKeys.roll.eligibleIssueIdsAll(),
      poolFor(OLD_POOL_VERSION),
      poolFor(POOL_VERSION),
    ),
  }
}

export function unsubscribeAll(observed: Partial<ReturnType<typeof observeAffectedKeys>>) {
  for (const entry of Object.values(observed)) entry?.unsubscribe()
}

export function rateHook(
  client: QueryClient,
  rate: ProtectedRollMutationApi['rate'],
) {
  const protectedApi: ProtectedRollMutationApi = { rate, snooze: vi.fn() }
  const cacheEffects = {
    applyRatedThreadCache: vi.fn(applyRatedThreadCache),
    applyCommittedRollDie: vi.fn(applyCommittedRollDie),
    invalidateRollResourcesAfterSnooze,
  } satisfies CacheEffectsApi
  return renderHook(
    () => useRate({ protectedApi, cacheEffects, queryClientInstance: client }),
    { wrapper: wrapperFor(client) },
  )
}

export function clearSnoozeCookie() {
  globalThis.document.cookie = 'comicpile_roll_snoozes=; expires=Thu, 01 Jan 1970 00:00:00 GMT; path=/'
}
