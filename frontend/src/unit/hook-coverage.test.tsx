import { renderHook, waitFor, act } from '../test/renderWithQueryClient'
import { createToastSpy } from './toastSpy'
import { ToastContextSpy } from './toastTestHarness'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { type ReactNode } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'
import { useMoveToBack, useMoveToFront, useMoveToPosition, useShuffleQueue } from '../hooks/useQueue'
import { useRate } from '../hooks/useRate'
import { useReroll, useRoll, useSetDie, useUnsnooze } from '../hooks/useRoll'
import { useStaleThreads } from '../hooks/useThread'

const toast = createToastSpy()
let transport: ReadingListTransport
let failPatchOnce: boolean
let failShuffleOnce: boolean
let failOfferOnce: boolean
let failRateOnce: boolean
let failDiceOnce: boolean
let failStaleOnce: boolean

function createWrapper() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  const Wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>
      <ToastContextSpy value={toast}>{children}</ToastContextSpy>
    </QueryClientProvider>
  )
  return Wrapper
}

function patchEntries() {
  return transport.ledger.requests().filter((r) => r.method === 'PATCH' && r.path.startsWith('/api/v2/queue-entries/'))
}

beforeEach(() => {
  failPatchOnce = false; failShuffleOnce = false; failOfferOnce = false
  failRateOnce = false; failDiceOnce = false; failStaleOnce = false
  const handlers: HandlerMap = {
    'PATCH /api/v2/queue-entries/1': () => {
      if (failPatchOnce) { failPatchOnce = false; return { status: 500, data: { detail: 'reorder failed' } } }
      return { data: {} }
    },
    'POST /api/v2/queue-orders': () => {
      if (failShuffleOnce) { failShuffleOnce = false; return { status: 500, data: { detail: 'shuffle failed' } } }
      return { data: {} }
    },
    'POST /api/v2/roll/offer': () => {
      if (failOfferOnce) { failOfferOnce = false; return { status: 500, data: { detail: 'offer failed' } } }
      return {
        data: {
          thread_id: 2, title: 'X-Men', issues_remaining: 4, queue_position: 2, die_size: 6, result: 4, offset: 0,
          snoozed_count: 0, snoozed_thread_id: null, issue_id: 201, issue_number: '1',
          next_issue_id: 202, next_issue_number: '2', total_issues: 4, reading_progress: null,
        },
      }
    },
    'POST /api/v2/roll/unsnooze': (request) => {
      const body = jsonBody<{ thread_id?: number }>(request)
      return { data: { thread_id: body.thread_id ?? 8, restored: false, snoozed_count: 0 } }
    },
    'POST /api/v2/roll/dice-command': (request) => {
      if (failDiceOnce) { failDiceOnce = false; return { status: 500, data: { detail: 'die failed' } } }
      const body = jsonBody<{ die?: number }>(request)
      return { data: { die_after: body.die ?? 6 } }
    },
    'PATCH /api/v2/issues/1': () => {
      if (failRateOnce) { failRateOnce = false; return { status: 500, data: { detail: 'rate failed' } } }
      return {
        data: {
          thread: {
            thread_id: 1, issues_remaining: 1, status: 'active', last_rating: 4,
            reading_progress: '30.0%', next_unread_issue_id: 2,
          },
          issue: { issue_id: 1, issue_number: '1', thread_title: 'Test', read_at: null },
          read_event_created: false, die_after: null,
        },
      }
    },
    'GET /api/v2/threads': (request) => {
      if (request.query.collection?.[0] === 'stale' && failStaleOnce) {
        failStaleOnce = false
        return { status: 500, data: { detail: 'stale fetch failed' } }
      }
      return { data: { threads: [], next_page_token: null, total_count: 0, active_count: 0, filtered_count: 0 } }
    },
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

describe('mutation hook success and failure paths', () => {
  it('runs queue and rating mutations', async () => {
    const position = renderHook(() => useMoveToPosition(), { wrapper: createWrapper() }); await act(async () => await position.result.current.mutate({ id: 1, position: 2 }))
    const front = renderHook(() => useMoveToFront(), { wrapper: createWrapper() }); await act(async () => await front.result.current.mutate(1))
    const back = renderHook(() => useMoveToBack(), { wrapper: createWrapper() }); await act(async () => await back.result.current.mutate(1))
    const shuffle = renderHook(() => useShuffleQueue(), { wrapper: createWrapper() }); await act(async () => await shuffle.result.current.mutate())
    expect(front.result.current.isError).toBe(false)
    expect(patchEntries().map((r) => jsonBody<{ position?: number }>(r).position)).toEqual([2, 1, 2147483647])
    expect(transport.calls('POST /api/v2/queue-orders')).toHaveLength(1)
    const rate = renderHook(() => useRate(), { wrapper: createWrapper() })
    await act(async () => await rate.result.current.mutate({ thread_id: 1, rating: 4, issue_id: 1, source: 'roll_offer' }))
    const rates = transport.ledger.requests().filter((r) => r.method === 'PATCH' && r.path === '/api/v2/issues/1')
    expect(rates).toHaveLength(1)
    expect(jsonBody<{ rating?: number }>(rates[0]!).rating).toBe(4)
    expect(rate.result.current.isError).toBe(false)
  })

  it('sets error state and rethrows mutation failures', async () => {
    failPatchOnce = true
    const { result } = renderHook(() => useMoveToFront(), { wrapper: createWrapper() })
    await act(async () => {
      await expect(result.current.mutate(1)).rejects.toThrow(/500/)
    })
    expect(result.current.isPending).toBe(false)
    await waitFor(() => expect(result.current.isError).toBe(true))

    failPatchOnce = true
    const back = renderHook(() => useMoveToBack(), { wrapper: createWrapper() })
    await act(async () => expect(back.result.current.mutate(1)).rejects.toThrow(/500/))
    failPatchOnce = true
    const position = renderHook(() => useMoveToPosition(), { wrapper: createWrapper() })
    await act(async () => expect(position.result.current.mutate({ id: 1, position: 2 })).rejects.toThrow(/500/))
    failShuffleOnce = true
    const shuffle = renderHook(() => useShuffleQueue(), { wrapper: createWrapper() })
    await act(async () => expect(shuffle.result.current.mutate()).rejects.toThrow(/500/))
    failRateOnce = true
    const rate = renderHook(() => useRate(), { wrapper: createWrapper() })
    await act(async () => expect(rate.result.current.mutate({ thread_id: 1, rating: 1, issue_id: 1, source: 'roll_offer' })).rejects.toThrow(/500/))
  })

  it('runs roll mutations', async () => {
    const roll = renderHook(() => useRoll(), { wrapper: createWrapper() }); await act(async () => await roll.result.current.mutate())
    const setDie = renderHook(() => useSetDie(), { wrapper: createWrapper() }); await act(async () => await setDie.result.current.mutate(6))
    const reroll = renderHook(() => useReroll(), { wrapper: createWrapper() }); await act(async () => await reroll.result.current.mutate())
    const unsnooze = renderHook(() => useUnsnooze(), { wrapper: createWrapper() }); await act(async () => await unsnooze.result.current.mutate(8))
    expect(transport.calls('POST /api/v2/roll/offer')).toHaveLength(2)
    const unsnoozes = transport.calls('POST /api/v2/roll/unsnooze')
    expect(unsnoozes).toHaveLength(1)
    expect(jsonBody<{ thread_id?: number }>(unsnoozes[0]!).thread_id).toBe(8)
    expect(roll.result.current.isError).toBe(false)
    failOfferOnce = true
    const failed = renderHook(() => useReroll(), { wrapper: createWrapper() })
    await act(async () => {
      await expect(failed.result.current.mutate()).rejects.toThrow(/500/)
    })
    expect(failed.result.current.isPending).toBe(false)
    await waitFor(() => expect(failed.result.current.isError).toBe(true))

    failOfferOnce = true
    const failedRoll = renderHook(() => useRoll(), { wrapper: createWrapper() })
    await act(async () => expect(failedRoll.result.current.mutate()).rejects.toThrow(/500/))
    failDiceOnce = true
    const failedDie = renderHook(() => useSetDie(), { wrapper: createWrapper() })
    await act(async () => expect(failedDie.result.current.mutate(6)).rejects.toThrow(/500/))
  })
})

describe('data hooks', () => {
  it('covers stale thread error path', async () => {
    failStaleOnce = true
    const stale = renderHook(() => useStaleThreads(), { wrapper: createWrapper() })
    await waitFor(() => expect(stale.result.current.isError).toBe(true))
  })
})
