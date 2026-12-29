import { act, renderHook, waitFor } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import type { Thread } from '../types'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import {
  useCreateThread,
  useReactivateThread,
  useStaleThreads,
  useThread,
  useUpdateThread,
} from '../hooks/useThread'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'

function createWrapper() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
}

type QueuedResponse = LedgerResponse | Promise<LedgerResponse>

function shift(queue: QueuedResponse[], fallback: QueuedResponse): QueuedResponse {
  return queue.length > 0 ? queue.shift()! : fallback
}

function heldResponse() {
  let resolve!: (value: LedgerResponse) => void
  let reject!: (reason?: unknown) => void
  const promise = new Promise<LedgerResponse>((res, rej) => { resolve = res; reject = rej })
  return { promise, resolve, reject }
}

let transport: ReadingListTransport
let detailResponses: QueuedResponse[]
let staleResponses: QueuedResponse[]
let createResponses: QueuedResponse[]
let updateResponses: QueuedResponse[]
let updateFallback: LedgerResponse
let reactivateResponses: QueuedResponse[]

beforeEach(() => {
  detailResponses = []
  staleResponses = []
  createResponses = []
  updateResponses = []
  updateFallback = { data: {} }
  reactivateResponses = []
  const handlers: HandlerMap = {
    'GET /api/v2/threads': () => shift(staleResponses, { data: { threads: [{ id: 3 }], next_page_token: null } }),
    'POST /api/v2/threads': () => shift(createResponses, { data: {} }),
  }
  for (const id of [2, 9, 10, 11, 44]) {
    handlers[`GET /api/v2/threads/${id}`] = (request) =>
      shift(detailResponses, { data: { id: Number(request.path.split('/').at(-1)) } })
  }
  for (const id of [7, 1]) {
    handlers[`PATCH /api/v2/threads/${id}`] = () => shift(updateResponses, updateFallback)
    handlers[`POST /api/v2/threads/${id}:reactivate`] = () => shift(reactivateResponses, { data: {} })
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

it('loads thread details and stale list', async () => {
  const wrapper = createWrapper()
  const { result: threadResult } = renderHook(() => useThread(2), { wrapper })
  const { result: staleResult } = renderHook(() => useStaleThreads(7), { wrapper })

  await waitFor(() => expect(threadResult.current.data).toEqual({ id: 2 }))
  await waitFor(() => expect(staleResult.current.data).toEqual([{ id: 3 }]))
  expect(transport.calls('GET /api/v2/threads/2')).toHaveLength(1)
  const staleCalls = transport.ledger.requests().filter(
    (request) => request.path === '/api/v2/threads' && request.query.collection?.[0] === 'stale',
  )
  expect(staleCalls).toHaveLength(1)
  expect(staleCalls[0]?.query.days).toEqual(['7'])
})

it('creates, updates, and reactivates threads', async () => {
  const wrapper = createWrapper()
  const { result: createResult } = renderHook(() => useCreateThread(), { wrapper })
  await act(async () => {
    await createResult.current.mutate({ title: 'New', issues_remaining: 5 })
  })

  const { result: updateResult } = renderHook(() => useUpdateThread(), { wrapper })
  await act(async () => {
    await updateResult.current.mutate({ id: 7, data: { title: 'Updated' } })
  })

  const { result: reactivateResult } = renderHook(() => useReactivateThread(), { wrapper })
  await act(async () => {
    await reactivateResult.current.mutate({ thread_id: 7, issues_to_add: 3 })
  })

  expect(jsonBody(transport.calls('POST /api/v2/threads')[0]!)).toEqual({
    title: 'New',
    issues_remaining: 5,
  })
  expect(jsonBody(transport.calls('PATCH /api/v2/threads/7')[0]!)).toEqual({
    title: 'Updated',
    update_mask: ['title'],
  })
  expect(jsonBody(transport.calls('POST /api/v2/threads/7:reactivate')[0]!)).toEqual({
    issues_to_add: 3,
  })
})

it('refreshes Roll and plan views when a thread is renamed (#5264)', async () => {
  const wrapper = createWrapper()
  const updatedThread: Thread = {
    id: 7,
    title: 'Renamed',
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
    manual_creator_credits: [],
  }
  updateFallback = { data: updatedThread }
  const invalidateQueries = vi.spyOn(queryClient, 'invalidateQueries').mockResolvedValue()

  const { result } = renderHook(() => useUpdateThread(), { wrapper })
  await act(async () => {
    await result.current.mutate({ id: 7, data: { title: 'Renamed' } })
  })

  expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.customCBLs.all })
  expect(invalidateQueries).toHaveBeenCalledWith({
    queryKey: queryKeys.thread.duplicateChecks(),
  })
})

it('handles empty ids, detail failures, and stale failures', async () => {
  const wrapper = createWrapper()
  const empty = renderHook(() => useThread(null), { wrapper })
  expect(empty.result.current.isPending).toBe(false)
  detailResponses.push({ status: 404, data: { detail: 'missing' } })
  const failed = renderHook(() => useThread(9), { wrapper })
  await waitFor(() => expect(failed.result.current.isError).toBe(true))
  staleResponses.push({ status: 500, data: { detail: 'stale failed' } })
  const stale = renderHook(() => useStaleThreads(), { wrapper })
  await waitFor(() => expect(stale.result.current.isError).toBe(true))
  staleResponses.push({ data: { threads: [], next_page_token: null } })
  await act(async () => stale.result.current.refetch())
})

it('marks all thread mutations as errors and resets pending state', async () => {
  const wrapper = createWrapper()
  createResponses.push({ status: 500, data: { detail: 'create failed' } })
  updateResponses.push({ status: 500, data: { detail: 'update failed' } })
  reactivateResponses.push({ status: 500, data: { detail: 'reactivate failed' } })
  const cases = [
    [useCreateThread, { title: 'x', issues_remaining: 1 }],
    [useUpdateThread, { id: 1, data: { title: 'x' } }],
    [useReactivateThread, { thread_id: 1, issues_to_add: 1 }],
  ] as const
  for (const [hook, payload] of cases) {
    const { result } = renderHook(() => hook(), { wrapper })
    // SAFETY: the payload supplies only the fields the mutation sends
    await expect(act(async () => result.current.mutate(payload as never))).rejects.toThrow()
    expect(result.current.isPending).toBe(false)
  }
})

it('handles non-Error mutation failures and stale refetch failures', async () => {
  const wrapper = createWrapper()
  createResponses.push({ status: 500, data: { detail: 'create string failure' } })
  updateResponses.push({ status: 500, data: { detail: 'update string failure' } })
  reactivateResponses.push({ status: 500, data: { detail: 'reactivate string failure' } })
  const cases = [
    [useCreateThread, { title: 'x', issues_remaining: 1 }],
    [useUpdateThread, { id: 1, data: { title: 'x' } }],
    [useReactivateThread, { thread_id: 1, issues_to_add: 1 }],
  ] as const
  for (const [hook, payload] of cases) {
    const { result } = renderHook(() => hook(), { wrapper })
    // SAFETY: the payload supplies only the fields the mutation sends
    await expect(act(async () => result.current.mutate(payload as never))).rejects.toBeDefined()
  }
  staleResponses.push({ status: 500, data: { detail: 'refetch failed' } })
  const { result } = renderHook(() => useStaleThreads(3), { wrapper })
  await waitFor(() => expect(result.current.isError).toBe(true))
  await expect(act(async () => result.current.refetch())).resolves.toBeUndefined()
})

it('ignores late detail and stale responses after unmount', async () => {
  const wrapper = createWrapper()
  const heldDetail = heldResponse()
  const heldStale = heldResponse()
  detailResponses.push(heldDetail.promise)
  staleResponses.push(heldStale.promise)
  const detail = renderHook(() => useThread(10), { wrapper })
  const stale = renderHook(() => useStaleThreads(10), { wrapper })
  detail.unmount()
  stale.unmount()
  await act(async () => {
    heldDetail.resolve({ data: { id: 10 } })
    heldStale.resolve({ data: { threads: [], next_page_token: null } })
    await Promise.resolve()
  })
})

it('ignores late detail and stale failures after unmount', async () => {
  const wrapper = createWrapper()
  const heldDetail = heldResponse()
  const heldStale = heldResponse()
  detailResponses.push(heldDetail.promise)
  staleResponses.push(heldStale.promise)
  const detail = renderHook(() => useThread(11), { wrapper })
  const stale = renderHook(() => useStaleThreads(11), { wrapper })
  detail.unmount()
  stale.unmount()
  await act(async () => {
    heldDetail.reject(new Error('late detail failure'))
    heldStale.reject(new Error('late stale failure'))
    await Promise.resolve()
  })
})

it('normalizes Axios mutation failures while preserving their details', async () => {
  const wrapper = createWrapper()
  createResponses.push({ status: 400, data: { detail: 'request failed' } })
  updateResponses.push({ status: 400, data: { detail: 'request failed' } })
  reactivateResponses.push({ status: 400, data: { detail: 'request failed' } })
  const cases = [
    [useCreateThread, { title: 'x', issues_remaining: 1 }],
    [useUpdateThread, { id: 1, data: { title: 'x' } }],
    [useReactivateThread, { thread_id: 1, issues_to_add: 1 }],
  ] as const
  for (const [hook, payload] of cases) {
    const { result } = renderHook(() => hook(), { wrapper })
    // SAFETY: the payload supplies only the fields the mutation sends
    await expect(act(async () => result.current.mutate(payload as never)))
      .rejects.toMatchObject({ isAxiosError: true, response: { status: 400 } })
  }
})

it('uses response details and ignores late hook results after unmount', async () => {
  const wrapper = createWrapper()
  createResponses.push({ status: 422, data: { detail: 'server detail' } })
  const { result } = renderHook(() => useCreateThread(), { wrapper })
  await expect(act(async () => result.current.mutate({ title: 'x', issues_remaining: 1 })))
    .rejects.toMatchObject({ response: { status: 422, data: { detail: 'server detail' } } })

  const held = heldResponse()
  detailResponses.push(held.promise)
  const pending = renderHook(() => useThread(44), { wrapper })
  pending.unmount()
  await act(async () => held.resolve({ data: { id: 44 } }))
})

it('ignores late stale-thread results after unmount', async () => {
  const wrapper = createWrapper()
  const held = heldResponse()
  staleResponses.push(held.promise)
  const pending = renderHook(() => useStaleThreads(14), { wrapper })
  pending.unmount()
  await act(async () => held.resolve({ data: { threads: [{ id: 14 }], next_page_token: null } }))
})
