import { type ReactNode } from 'react'
import { act, renderHook, waitFor } from '@testing-library/react'
import { QueryClient, QueryClientProvider, useQuery } from '@tanstack/react-query'
import { beforeEach, expect, it, vi } from 'vitest'
import { useRate } from '../hooks/useRate'
import { applyRatedThreadCache } from '../query/cacheEffects'
import { queryKeys } from '../query/queryKeys'
import { protectedRollMutationApi } from '../services/protectedRollMutationApi'
import type { RatePayload, Thread } from '../types'

// Deliberately DO NOT mock ../query/cacheEffects here: the whole point of this
// file is to exercise the real applyRatedThreadCache against a live scoped
// die-state observer. The existing useRate.test.tsx mocks it and can only
// assert the option was passed, not that a second GET was actually avoided.
vi.mock('../services/protectedRollMutationApi', () => ({
  protectedRollMutationApi: { rate: vi.fn(), snooze: vi.fn(), scopedSnapshot: vi.fn() },
}))

const mockedRate = vi.mocked(protectedRollMutationApi.rate)

const thread: Thread = {
  id: 1,
  title: 'Saga',
  issues_remaining: 3,
  total_issues: 10,
  queue_position: 2,
  status: 'active',
  is_blocked: false,
  blocking_reasons: [],
  last_activity_at: null,
  last_rating: null,
  notes: null,
  is_test: false,
  created_at: '2026-08-03T00:00:00Z',
}

let dieStateFetches = 0

function makeClient(): QueryClient {
  return new QueryClient({
    defaultOptions: {
      queries: { retry: false, gcTime: Infinity },
      mutations: { retry: false },
    },
  })
}

/**
 * Mounts a live scoped die-state observer on the same client the cache
 * effect invalidates. Invalidating die-state re-runs `queryFn`, so a
 * duplicate GET is directly observable rather than inferred.
 */
function DieStateObserver() {
  useQuery({
    queryKey: queryKeys.roll.dieState(),
    queryFn: async () => {
      dieStateFetches += 1
      return { die: 6, ladder: [2, 4, 6, 8, 10, 12, 20], default_die: 6, last_roll: null }
    },
    // Finite staleTime keeps the observer non-static: TanStack skips refetch
    // for queries whose observers all use a static (Infinity) staleTime.
    staleTime: 30_000,
  })
  return null
}

function Harness({ client, children }: { client: QueryClient; children: ReactNode }) {
  return (
    <QueryClientProvider client={client}>
      <DieStateObserver />
      {children}
    </QueryClientProvider>
  )
}

beforeEach(() => {
  vi.clearAllMocks()
  dieStateFetches = 0
  mockedRate.mockResolvedValue(thread)
  globalThis.document.cookie = 'comicpile_roll_snoozes=; expires=Thu, 01 Jan 1970 00:00:00 GMT'
})

it('issues exactly one scoped refetch when useRate owns the authoritative refresh (#5264)', async () => {
  const client = makeClient()
  const wrapper = ({ children }: { children: ReactNode }) => (
    <Harness client={client}>{children}</Harness>
  )
  const { result } = renderHook(() => useRate({ queryClientInstance: client }), { wrapper })

  // Settle the observer's initial fetch, then count only the rating path.
  await waitFor(() => expect(dieStateFetches).toBe(1))
  dieStateFetches = 0

  const payload: RatePayload = {
    thread_id: thread.id,
    rating: 4,
    issue_id: 1,
    source: 'roll_offer',
  }
  await act(async () => {
    await result.current.mutate(payload)
  })

  // Exactly one refetch: the authoritative scoped refresh owned by the
  // rating flow. The real applyRatedThreadCache ran with
  // refetchRollResources:false, so it only marked the scoped resources stale
  // and the live observer above did not refetch. The control test below
  // proves this observer does detect a refetch when one is triggered.
  await waitFor(() => expect(dieStateFetches).toBe(1))
})

it('proves the live observer detects a scoped refetch under the default cache effect', async () => {
  const client = makeClient()
  const wrapper = ({ children }: { children: ReactNode }) => (
    <Harness client={client}>{children}</Harness>
  )
  renderHook(() => useRate({ queryClientInstance: client }), { wrapper })

  await waitFor(() => expect(dieStateFetches).toBe(1))
  dieStateFetches = 0

  // Control: the default (refetching) invalidation must re-run the observer's
  // query. No code here calls the die-state API directly, so this refetch can
  // only have come from the live observer. That proves the observer is
  // actually watching, making the useRate test's one-refetch count
  // non-vacuous: if its cache effect had refetched, that test would have
  // seen two.
  await act(async () => {
    await applyRatedThreadCache(client, thread)
  })
  await waitFor(() => expect(dieStateFetches).toBe(1))
})
