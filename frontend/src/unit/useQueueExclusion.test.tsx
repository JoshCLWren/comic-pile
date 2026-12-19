import { renderHook, waitFor } from '../test/renderWithQueryClient'
import type { PropsWithChildren } from 'react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { AxiosAdapter } from 'axios'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import {
  useExcludedThreads,
  useRestoreExclusionGroup,
  useRestoreThread,
  type QueueInvalidateFn,
  type RestoreThreadApi,
} from '../hooks/useQueue'
import { useExcludeThread } from '../hooks/useThread'
import api from '../services/api'
import type { ThreadListResponse } from '../types/threadQueue'
import {
  installNetworkLedger,
  type LedgerResponse,
  type NetworkLedger,
} from '../test/network-budget/requestLedger'
import type { ThreadListItem } from '../types'

const LIST = 'GET /api/v2/threads'
const EXCLUDE = 'POST /api/v2/queue-exclusions'
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let listAnswer: LedgerResponse
let excludeBodies: unknown[]

function calls(key: string) {
  return ledger.requests().filter(request => `${request.method} ${request.path}` === key)
}

// The restore hooks take their API as a dependency, so these doubles are
// passed in directly; only the list and exclude reads go over the transport.
const mockRestore = vi.fn<RestoreThreadApi['restore']>()
const mockRestoreGroup = vi.fn<RestoreThreadApi['restoreExclusionGroup']>()

const invalidate = vi.fn<QueueInvalidateFn>()
const restoreApi: RestoreThreadApi = {
  restore: mockRestore,
  restoreExclusionGroup: mockRestoreGroup,
}

function makeThread(overrides: Partial<ThreadListItem> = {}): ThreadListItem {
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
    notes: null,
    created_at: '2024-01-01T00:00:00Z',
    manual_creator_credits: [],
    tags: [],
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

function excludedPage(threads: ThreadListItem[]): LedgerResponse {
  const page: ThreadListResponse = { active_count: threads.length, threads, next_page_token: null }
  return { data: page }
}

beforeEach(() => {
  vi.clearAllMocks()
  listAnswer = excludedPage([makeThread()])
  excludeBodies = []
  ledger = installNetworkLedger(api, {
    handlers: {
      [LIST]: () => listAnswer,
      // The hooks ignore the write response and reconcile through cache
      // invalidation, so it only mirrors the v2 wire shape (#5933).
      [EXCLUDE]: () => ({ data: { group: null, excluded_thread_ids: [7] } }),
    },
  })
  // SAFETY: the ledger installs an axios adapter on the client it is given.
  const ledgerAdapter = api.defaults.adapter as AxiosAdapter
  api.defaults.adapter = config => {
    if (config.method === 'post' && config.url?.endsWith('/v2/queue-exclusions')) {
      excludeBodies.push(JSON.parse(String(config.data)))
    }
    return ledgerAdapter(config)
  }
  mockRestore.mockResolvedValue({ restored_thread_ids: [7] })
  invalidate.mockResolvedValue()
})

afterEach(() => {
  expect(ledger.unhandled().filter(request => request !== 'GET /api/v2/auth/csrf')).toEqual([])
  api.defaults.adapter = originalAdapter
})

describe('useExcludedThreads', () => {
  it('requests exactly one bounded excluded-library page', async () => {
    const wrapper = createWrapper()
    const { result } = renderHook(() => useExcludedThreads(true), { wrapper })

    await waitFor(() => expect(result.current.isPending).toBe(false))

    expect(calls(LIST).map(request => request.query)).toEqual([
      { collection: ['excluded'], sort: ['created'], page_size: ['50'] },
    ])
    expect(result.current.threads.map((thread) => thread.id)).toEqual([7])
    expect(result.current.isError).toBe(false)
  })

  it('does not request the library while disabled', () => {
    const wrapper = createWrapper()
    renderHook(() => useExcludedThreads(false), { wrapper })

    expect(calls(LIST)).toEqual([])
  })

  it('reports an empty shelf rather than failing when nothing is excluded', async () => {
    listAnswer = excludedPage([])
    const wrapper = createWrapper()
    const { result } = renderHook(() => useExcludedThreads(true), { wrapper })

    await waitFor(() => expect(result.current.isPending).toBe(false))

    expect(result.current.threads).toEqual([])
    expect(result.current.isError).toBe(false)
  })

  it('surfaces a failed library read instead of pretending it is empty', async () => {
    listAnswer = { status: 503, data: { detail: 'excluded library unavailable' } }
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

    expect(excludeBodies).toEqual([{ thread_ids: [7] }])
    expect(result.current.isPending).toBe(false)
  })
})