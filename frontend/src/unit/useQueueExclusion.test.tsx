import { renderHook, waitFor } from '@testing-library/react'
import type { PropsWithChildren } from 'react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  useExcludedThreads,
  useRestoreExclusionGroup,
  useRestoreThread,
  type QueueInvalidateFn,
  type RestoreThreadApi,
} from '../hooks/useQueue'
import { useExcludeThread } from '../hooks/useThread'
import { threadsApi as realThreadsApi } from '../services/api-threads'
import type { Thread } from '../types'

// SAFETY: each double stands in for one threadsApi method with that method's
// own argument list and resolved value, so the module double matches the real
// service surface these hooks consume.
const mockListExcluded = vi.fn<typeof realThreadsApi.listExcluded>()
const mockRestore = vi.fn<RestoreThreadApi['restore']>()
const mockRestoreGroup = vi.fn<RestoreThreadApi['restoreExclusionGroup']>()
const mockExclude = vi.fn<typeof realThreadsApi.exclude>()

vi.mock('../services/api-threads', () => ({
  threadsApi: {
    listExcluded: (...args: Parameters<typeof realThreadsApi.listExcluded>) =>
      mockListExcluded(...args),
    restore: (...args: Parameters<RestoreThreadApi['restore']>) => mockRestore(...args),
    restoreExclusionGroup: (...args: Parameters<RestoreThreadApi['restoreExclusionGroup']>) =>
      mockRestoreGroup(...args),
    exclude: (...args: Parameters<typeof realThreadsApi.exclude>) => mockExclude(...args),
  },
}))

const invalidate = vi.fn<QueueInvalidateFn>()
const restoreApi: RestoreThreadApi = {
  restore: mockRestore,
  restoreExclusionGroup: mockRestoreGroup,
}

function makeThread(overrides: Partial<Thread> = {}): Thread {
  return {
    id: 7,
    title: 'Descender',
    status: 'excluded',
    queue_position: 0,
    issues_remaining: 4,
    total_issues: 10,
    is_blocked: false,
    blocking_reasons: [],
    last_activity_at: null,
    last_rating: null,
    notes: null,
    is_test: false,
    created_at: '2024-01-01T00:00:00Z',
    ...overrides,
  }
}

function createWrapper() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  return function Wrapper({ children }: PropsWithChildren) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
}

beforeEach(() => {
  vi.clearAllMocks()
  mockListExcluded.mockResolvedValue({
    active_count: 1,
    threads: [makeThread()],
    next_page_token: null,
  })
  // Both hooks ignore the write response and reconcile through cache
  // invalidation, so the doubles only mirror the v2 wire shapes (#5933).
  mockRestore.mockResolvedValue({ restored_thread_ids: [7] })
  mockExclude.mockResolvedValue({ group: null, excluded_thread_ids: [7] })
  invalidate.mockResolvedValue()
})

describe('useExcludedThreads', () => {
  it('requests exactly one bounded excluded-library page', async () => {
    const wrapper = createWrapper()
    const { result } = renderHook(() => useExcludedThreads(true), { wrapper })

    await waitFor(() => expect(result.current.isPending).toBe(false))

    expect(mockListExcluded).toHaveBeenCalledTimes(1)
    expect(mockListExcluded).toHaveBeenCalledWith(undefined, 'created', null, 50)
    expect(result.current.threads.map((thread) => thread.id)).toEqual([7])
    expect(result.current.isError).toBe(false)
  })

  it('does not request the library while disabled', () => {
    const wrapper = createWrapper()
    renderHook(() => useExcludedThreads(false), { wrapper })

    expect(mockListExcluded).not.toHaveBeenCalled()
  })

  it('reports an empty shelf rather than failing when nothing is excluded', async () => {
    mockListExcluded.mockResolvedValue({
      active_count: 0,
      threads: [],
      next_page_token: null,
    })
    const wrapper = createWrapper()
    const { result } = renderHook(() => useExcludedThreads(true), { wrapper })

    await waitFor(() => expect(result.current.isPending).toBe(false))

    expect(result.current.threads).toEqual([])
    expect(result.current.isError).toBe(false)
  })

  it('surfaces a failed library read instead of pretending it is empty', async () => {
    mockListExcluded.mockRejectedValue(new Error('excluded library unavailable'))
    const wrapper = createWrapper()
    const { result } = renderHook(() => useExcludedThreads(true), { wrapper })

    await waitFor(() => expect(result.current.isError).toBe(true))

    expect(result.current.threads).toEqual([])
  })
})

describe('useRestoreThread', () => {
  it('restores through the non-destructive endpoint and reconciles the queue', async () => {
    const wrapper = createWrapper()
    const { result } = renderHook(() => useRestoreThread({ api: restoreApi, invalidate }), {
      wrapper,
    })

    await result.current.mutate(7)

    expect(mockRestore).toHaveBeenCalledWith(7)
    expect(invalidate).toHaveBeenCalledTimes(1)
    expect(result.current.isPending).toBe(false)
  })

  it('does not reconcile the cache when the restore fails', async () => {
    mockRestore.mockRejectedValue(new Error('restore rejected'))
    const wrapper = createWrapper()
    const { result } = renderHook(() => useRestoreThread({ api: restoreApi, invalidate }), {
      wrapper,
    })

    await expect(result.current.mutate(7)).rejects.toThrow('restore rejected')

    expect(invalidate).not.toHaveBeenCalled()
    await waitFor(() => expect(result.current.isError).toBe(true))
  })
})

describe('useRestoreExclusionGroup', () => {
  it('restores a whole exclusion group and reconciles the queue', async () => {
    mockRestoreGroup.mockResolvedValueOnce({ restored_thread_ids: [7] })
    const wrapper = createWrapper()
    const { result } = renderHook(
      () => useRestoreExclusionGroup({ api: restoreApi, invalidate }),
      { wrapper },
    )

    await result.current.mutate(9)

    expect(mockRestoreGroup).toHaveBeenCalledWith(9)
    expect(invalidate).toHaveBeenCalledTimes(1)
    expect(result.current.isPending).toBe(false)
  })

  it('logs the failure and skips cache reconciliation', async () => {
    const consoleError = vi.spyOn(console, 'error').mockImplementation(() => {})
    mockRestoreGroup.mockRejectedValueOnce(new Error('group restore rejected'))
    const wrapper = createWrapper()
    const { result } = renderHook(
      () => useRestoreExclusionGroup({ api: restoreApi, invalidate }),
      { wrapper },
    )

    await expect(result.current.mutate(9)).rejects.toThrow('group restore rejected')

    expect(invalidate).not.toHaveBeenCalled()
    await waitFor(() => expect(result.current.isError).toBe(true))
    expect(consoleError).toHaveBeenCalledWith(
      'Failed to restore exclusion group:',
      'group restore rejected',
    )
    consoleError.mockRestore()
  })
})

describe('useExcludeThread', () => {
  it('removes a series through the reversible endpoint, never the destructive one', async () => {
    const wrapper = createWrapper()
    const { result } = renderHook(() => useExcludeThread(), { wrapper })

    await result.current.mutate(7)

    expect(mockExclude).toHaveBeenCalledWith(7)
    expect(result.current.isPending).toBe(false)
  })
})