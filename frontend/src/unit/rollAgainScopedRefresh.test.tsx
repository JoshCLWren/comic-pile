/**
 * #6029 / #6026: a committed Roll Again must refresh the committed die and the
 * committed pool the board renders, and a manual pick must never clear a
 * series' browser-owned snooze.
 *
 * The hooks run against a real QueryClient with injected transports, so the
 * assertions cover the actual cache wiring: before the fix the action-sheet
 * snooze path only republished bootstrap, leaving the header on the pre-snooze
 * die and the board on a stale pool.
 */
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, renderHook, waitFor } from '@testing-library/react'
import type { ReactNode } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { useSnooze } from '../hooks/useSnooze'
import { useRollDieState, useRollEligibleIssueIds } from '../hooks/useRollResources'
import { createRollApi, readRollSnoozes, writeRollSnoozes } from '../services/api-roll'
import { createThreadsApi } from '../services/api-threads'
import type { ProtectedRollMutationApi, RollBootstrapApi } from '../services/apiTypes'
import type { HttpClient } from '../services/httpClient'
import type { RollResourcesApi } from '../services/rollResourcesApi'
import type { RollBootstrapResponse } from '../types/rollBootstrap'
import { cast } from '../utils/cast'
import { hasProperty, isObject, isString } from '../utils/runtimeChecks'

const LADDER = [2, 4, 6, 8, 10, 12, 20]

function bootstrapState(pendingThreadId: number): RollBootstrapResponse {
  return {
    session_id: 1,
    user_id: 1,
    pending_thread_id: pendingThreadId,
    last_rolled_result: 1,
    session_mode: {
      active_bandwidth: null,
      predicted_bandwidth: null,
      bandwidth_confidence: null,
      bandwidth_source: null,
      bandwidth_version: null,
      active_intent: null,
      predicted_intent: null,
      intent_confidence: null,
      intent_source: null,
      intent_version: null,
      session_mode_correction_guidance: null,
    },
    active_thread: null,
    roll_pool: [],
    snoozed_threads: [],
    snoozed_count: 0,
  }
}

/**
 * A server holding the committed die and the committed pool for series 1-12
 * in queue order: exclude browser snoozes, then take the first `die` series.
 */
function fakeServer() {
  let die = 6
  const resources = {
    dieState: vi.fn(async () => ({ die, ladder: LADDER, default_die: 6, last_roll: null })),
    eligibleIssueIds: vi.fn(async (snoozed: readonly number[] = []) => {
      const threadIds = Array.from({ length: 12 }, (_, index) => index + 1)
        .filter((id) => !snoozed.includes(id))
        .slice(0, die)
      return {
        die,
        issue_ids: threadIds.map((id) => id * 100),
        thread_ids: threadIds,
        pool_reason: 'ready' as const,
      }
    }),
    issueCards: vi.fn(async () => ({ items: [] })),
  }
  // Roll Again with series 1 pending: one snooze, d6 -> d8, a new winner.
  const protectedApi = {
    rate: vi.fn(),
    bootstrap: vi.fn(),
    snooze: vi.fn(async () => {
      die = 8
      writeRollSnoozes([...readRollSnoozes(), 1])
      return { current_die: 8, pending_thread_id: 2, reading_mode_suggested: false, correction: null }
    }),
  }
  const bootstrapApi = {
    get: vi.fn(async () => bootstrapState(2)),
    switchPrerequisite: vi.fn(),
  }
  return {
    // SAFETY: the fake implements the three transport calls the hooks make.
    resources: cast<RollResourcesApi>(resources),
    protectedApi: cast<ProtectedRollMutationApi>(protectedApi),
    bootstrapApi: cast<RollBootstrapApi>(bootstrapApi),
    resourceCalls: resources,
  }
}

function renderRollAgain(server: ReturnType<typeof fakeServer>) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: 30_000 } } })
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  )
  return renderHook(
    () => {
      // The page reads the cookie on every render and keys the pool by it.
      const snoozed = readRollSnoozes()
      return {
        die: useRollDieState(server.resources),
        eligible: useRollEligibleIssueIds(snoozed, server.resources),
        snooze: useSnooze({ protectedApi: server.protectedApi, bootstrapApi: server.bootstrapApi }),
      }
    },
    { wrapper },
  )
}

beforeEach(() => {
  writeRollSnoozes([])
})

describe('Roll Again refreshes the committed die and pool (#6029)', () => {
  it('moves the header die from d6 to d8 and the pool to the d8 window without the passed series', async () => {
    const server = fakeServer()
    const view = renderRollAgain(server)

    await waitFor(() => expect(view.result.current.die.data?.die).toBe(6))
    await waitFor(() => expect(view.result.current.eligible.data?.thread_ids).toEqual([1, 2, 3, 4, 5, 6]))

    await act(async () => {
      const outcome = await view.result.current.snooze.mutate(1)
      expect(outcome.refreshed).toBe(true)
    })

    // Inside the 30s stale window: only the post-commit invalidation can
    // make these refetch, so a skipped refresh fails here.
    await waitFor(() => expect(view.result.current.die.data?.die).toBe(8))
    await waitFor(() =>
      expect(view.result.current.eligible.data?.thread_ids).toEqual([2, 3, 4, 5, 6, 7, 8, 9]),
    )
    expect(view.result.current.eligible.data?.die).toBe(8)
    expect(server.resourceCalls.dieState).toHaveBeenCalledTimes(2)
  })
})

describe('A manual pick never silently unsnoozes (#6029)', () => {
  function fakeHttp(): HttpClient {
    // SAFETY: these scoped transport responses supply the fields read by the correction.
    return cast<HttpClient>({
      get: vi.fn(async (url: string) => url.endsWith('/issues')
        ? { issues: [{ id: 1, issue_number: '1', status: 'unread' }, { id: 2, issue_number: '2', status: 'unread' }], next_page_token: null }
        : { id: 4, status: 'active', next_unread_issue_id: 2, next_unread_issue_number: '2' }),
      post: vi.fn(async () => ({ thread_id: 4 })),
    })
  }

  // Reading a snoozed series directly is legal, but the temporary exclusion
  // stays until explicit Unsnooze, Reset Dice or midnight.
  it('keeps the snooze cookie after set-pending commits', async () => {
    writeRollSnoozes([3, 4, 9])
    await createThreadsApi(fakeHttp()).setPending(4)
    expect(readRollSnoozes()).toEqual([3, 4, 9])
  })

  it('keeps the snooze cookie after setCurrentIssue commits', async () => {
    writeRollSnoozes([4, 9])
    await createThreadsApi(fakeHttp()).setCurrentIssue(4, '2')
    expect(readRollSnoozes()).toEqual([4, 9])
  })
})

/** The idempotency key the offer command posted, read without a type assertion. */
function idempotencyKey(call: unknown[]): string | null {
  const body = call[1]
  return isObject(body) && hasProperty(body, 'idempotency_key') && isString(body.idempotency_key)
    ? body.idempotency_key
    : null
}

describe('A lost Roll Again response is recovered by replaying its key (#6029)', () => {
  it('replays the same idempotency key and records the passed series once', async () => {
    writeRollSnoozes([5])
    globalThis.sessionStorage.clear()
    const lost = Object.assign(new Error('timeout of 10000ms exceeded'), { code: 'ECONNABORTED' })
    const committed = { thread_id: 2, die_size: 8, snoozed_thread_id: 1 }
    const post = vi.fn()
      // The server committed the offer, but the response never arrived.
      .mockRejectedValueOnce(lost)
      // Same key: the server returns the stored offer instead of rolling again.
      .mockResolvedValueOnce(committed)
    // SAFETY: only `post` is exercised by the offer command.
    const api = createRollApi(cast<HttpClient>({ post }))

    await expect(api.reroll()).rejects.toBe(lost)
    // Until a response arrives the passed series is unknown: nothing invented.
    expect(readRollSnoozes()).toEqual([5])

    await expect(api.reroll()).resolves.toMatchObject({ snoozed_thread_id: 1, die_size: 8 })
    const keys = post.mock.calls.map((call: unknown[]) => idempotencyKey(call))
    expect(keys).toHaveLength(2)
    expect(keys[0]).toMatch(/^roll-offer-[0-9a-f]{32}$/)
    expect(keys[0]).toBe(keys[1])
    expect(readRollSnoozes()).toEqual([5, 1])

    // The intent is consumed: the next Roll Again is a new key.
    post.mockResolvedValueOnce({ thread_id: 3, die_size: 10, snoozed_thread_id: 2 })
    await api.reroll()
    expect(idempotencyKey(post.mock.calls[2] ?? [])).not.toBe(keys[0])
    expect(readRollSnoozes()).toEqual([5, 1, 2])
  })
})
