import { act, renderHook, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { useRollBootstrap } from '../hooks/useRollBootstrap'
import { queryClient } from '../query/queryClient'
import type { RollBootstrapResponse } from '../types/rollBootstrap'
import { cast } from '../utils/cast'
import { ToastProvider } from '../contexts/ToastProvider'

function makeBootstrapApi() {
  return { get: vi.fn(), switchPrerequisite: vi.fn() }
}

const bootstrapApi = makeBootstrapApi()
const mockedBootstrap = bootstrapApi.get

const bootstrapResponse: RollBootstrapResponse = {
  user_id: 1,
  pending_thread_id: null,
  last_rolled_result: null,
  active_thread: null,
  roll_pool: [],
  snoozed_threads: [],
  snoozed_count: 0,
}

function deferred<T>() {
  let resolve!: (value: T) => void
  let reject!: (reason?: unknown) => void
  const promise = new Promise<T>((promiseResolve, promiseReject) => {
    resolve = promiseResolve
    reject = promiseReject
  })
  return { promise, resolve, reject }
}

function renderBootstrap() {
  return renderHook(() => useRollBootstrap(bootstrapApi), {
    wrapper: ({ children }: { children: React.ReactNode }) => (
      <QueryClientProvider client={queryClient}>
        <ToastProvider>{children}</ToastProvider>
      </QueryClientProvider>
    ),
  })
}

beforeEach(() => {
  bootstrapApi.get.mockReset()
  localStorage.clear()
})

describe('useRollBootstrap', () => {
  it('loads bootstrap data and exposes a successful refetch', async () => {
    mockedBootstrap.mockResolvedValue(bootstrapResponse)

    const { result } = renderBootstrap()

    expect(result.current.isPending).toBe(true)
    expect(result.current.data).toBeNull()

    await waitFor(() => expect(result.current.isPending).toBe(false))

    expect(result.current.data).toBe(bootstrapResponse)
    expect(result.current.isError).toBe(false)
    expect(result.current.error).toBeNull()

    await act(async () => {
      await expect(result.current.refetch()).resolves.toBe(bootstrapResponse)
    })

    expect(mockedBootstrap).toHaveBeenCalledTimes(2)
  })

  it('records Error failures and clears them before a successful retry', async () => {
    mockedBootstrap
      .mockRejectedValueOnce(new Error('bootstrap unavailable'))
      .mockResolvedValueOnce(bootstrapResponse)

    const { result } = renderBootstrap()

    await waitFor(() => expect(result.current.isError).toBe(true))

    expect(result.current.error).toEqual(new Error('bootstrap unavailable'))
    expect(result.current.isPending).toBe(false)

    await act(async () => {
      await result.current.refetch()
    })

    // React Query transitions an errored observer back to success asynchronously
    // after a successful refetch; await that transition before asserting.
    await waitFor(() => expect(result.current.data).toBe(bootstrapResponse))
    expect(result.current.isError).toBe(false)
    expect(result.current.error).toBeNull()
    expect(result.current.isPending).toBe(false)
  })

  it('treats a no-active-session 404 as an empty projection without retrying', async () => {
    queryClient.clear()
    mockedBootstrap.mockRejectedValue(
      Object.assign(new Error('No active session'), {
        response: { status: 404, data: { detail: 'No active session' } },
      }),
    )

    const { result } = renderBootstrap()

    await waitFor(() => expect(result.current.isPending).toBe(false))

    // The read-only projection never creates a session (#4490); the Roll page
    // renders from scoped resources and the first write initializes it (#6497).
    expect(result.current.data).toBeNull()
    expect(result.current.isError).toBe(false)
    expect(result.current.error).toBeNull()
    expect(mockedBootstrap).toHaveBeenCalledTimes(1)
  })

  it('normalizes non-Error failures', async () => {
    mockedBootstrap.mockRejectedValue('offline')

    const { result } = renderBootstrap()

    await waitFor(() => expect(result.current.isPending).toBe(false))

    expect(result.current.data).toBeNull()
    expect(result.current.isError).toBe(true)
    expect(result.current.error).toEqual(
      new Error('Failed to fetch roll bootstrap'),
    )
  })

  it('still loads when reading the persisted session id fails', async () => {
    const originalStorage = window.localStorage
    Object.defineProperty(window, 'localStorage', {
      configurable: true,
      value: {
        getItem: vi.fn(() => {
          throw new Error('storage unavailable')
        }),
        setItem: vi.fn(),
        clear: vi.fn(),
      },
    })
    mockedBootstrap.mockResolvedValue(bootstrapResponse)

    try {
      const { result } = renderBootstrap()

      await waitFor(() => expect(result.current.isPending).toBe(false))

      expect(result.current.data).toBe(bootstrapResponse)
      expect(result.current.isError).toBe(false)
      expect(result.current.error).toBeNull()
      expect(window.localStorage.setItem).not.toHaveBeenCalled()
    } finally {
      Object.defineProperty(window, 'localStorage', {
        configurable: true,
        value: originalStorage,
      })
    }
  })

  it('still loads when persisting the session id fails', async () => {
    const originalStorage = window.localStorage
    Object.defineProperty(window, 'localStorage', {
      configurable: true,
      value: {
        getItem: vi.fn(() => null),
        setItem: vi.fn(() => {
          throw new Error('storage unavailable')
        }),
        clear: vi.fn(),
      },
    })
    mockedBootstrap.mockResolvedValue(bootstrapResponse)

    try {
      const { result } = renderBootstrap()

      await waitFor(() => expect(result.current.isPending).toBe(false))

      expect(result.current.data).toBe(bootstrapResponse)
      expect(result.current.isError).toBe(false)
      expect(result.current.error).toBeNull()
    } finally {
      Object.defineProperty(window, 'localStorage', {
        configurable: true,
        value: originalStorage,
      })
    }
  })

  it('does not write session greeting storage (session greeting removed)', async () => {
    localStorage.setItem('comic_pile_last_session_id_1', '99')
    mockedBootstrap.mockResolvedValue(bootstrapResponse)

    const { result } = renderBootstrap()

    await waitFor(() => expect(result.current.isPending).toBe(false))
    expect(result.current.data).toBe(bootstrapResponse)
    expect(localStorage.getItem('comic_pile_last_session_id_1')).toBe('99')

    await act(async () => {
      await result.current.refetch()
    })

    expect(result.current.data).toBe(bootstrapResponse)
    expect(result.current.isError).toBe(false)
    expect(localStorage.getItem('comic_pile_last_session_id_1')).toBe('99')
  })

  it('loads bootstrap when the response has no user id (no session greeting side effects)', async () => {
    // SAFETY: Spreading the valid bootstrapResponse and overriding user_id to undefined preserves the RollBootstrapResponse shape.
    const anonymousResponse = cast<RollBootstrapResponse>({
      ...bootstrapResponse,
      user_id: undefined,
    })
    mockedBootstrap.mockResolvedValue(anonymousResponse)

    const { result } = renderBootstrap()

    await waitFor(() => expect(result.current.isPending).toBe(false))

    expect(result.current.data).toBe(anonymousResponse)
    expect(localStorage.getItem('comic_pile_last_session_id_anonymous')).toBeNull()
  })

  it('does not mutate malformed stored session id (session greeting removed)', async () => {
    localStorage.setItem('comic_pile_last_session_id_1', 'not-a-number')
    mockedBootstrap.mockResolvedValue(bootstrapResponse)

    const { result } = renderBootstrap()

    await waitFor(() => expect(result.current.isPending).toBe(false))

    expect(result.current.data).toBe(bootstrapResponse)
    expect(result.current.isError).toBe(false)
    expect(localStorage.getItem('comic_pile_last_session_id_1')).toBe('not-a-number')
  })
})

describe('useRollBootstrap retry progress (issue #3429)', () => {
  function renderWithRetry(retry: number, retryDelay = 10) {
    const client = new QueryClient({
      defaultOptions: { queries: { retry, retryDelay } },
    })
    return renderHook(() => useRollBootstrap(bootstrapApi), {
      wrapper: ({ children }: { children: React.ReactNode }) => (
        <QueryClientProvider client={client}>
          <ToastProvider>{children}</ToastProvider>
        </QueryClientProvider>
      ),
    })
  }

  it('reports zero failures on the fast path', async () => {
    mockedBootstrap.mockResolvedValue(bootstrapResponse)

    const { result } = renderWithRetry(1)

    await waitFor(() => expect(result.current.isPending).toBe(false))

    expect(result.current.data).toBe(bootstrapResponse)
    expect(result.current.failureCount).toBe(0)
    expect(result.current.isRetrying).toBe(false)
  })

  it('records failed attempts while a timed-out bootstrap is retried', async () => {
    mockedBootstrap.mockRejectedValue(new Error('timeout of 10000ms exceeded'))

    const { result } = renderWithRetry(1)

    await waitFor(() => expect(result.current.isError).toBe(true))

    expect(mockedBootstrap).toHaveBeenCalledTimes(2)
    expect(result.current.failureCount).toBe(2)
    expect(result.current.isRetrying).toBe(false)
  })

  it('resets the failure count after a retry succeeds', async () => {
    mockedBootstrap
      .mockRejectedValueOnce(new Error('timeout of 10000ms exceeded'))
      .mockResolvedValue(bootstrapResponse)

    const { result } = renderWithRetry(1)

    await waitFor(() => expect(result.current.data).toBe(bootstrapResponse))

    expect(mockedBootstrap).toHaveBeenCalledTimes(2)
    expect(result.current.failureCount).toBe(0)
    expect(result.current.isRetrying).toBe(false)
    expect(result.current.isError).toBe(false)
  })

  it('stays bounded while an automatic retry is still in flight', async () => {
    const gate = deferred<RollBootstrapResponse>()
    mockedBootstrap
      .mockRejectedValueOnce(new Error('timeout of 10000ms exceeded'))
      .mockReturnValue(gate.promise)

    const { result } = renderWithRetry(1, 200)

    await waitFor(() => expect(result.current.isRetrying).toBe(true))

    expect(result.current.isPending).toBe(true)
    expect(result.current.data).toBeNull()

    await act(async () => {
      gate.resolve(bootstrapResponse)
    })

    await waitFor(() => expect(result.current.data).toBe(bootstrapResponse))
    expect(result.current.isRetrying).toBe(false)
  })

  it('keeps the bounded retry state while a user-initiated retry is in flight', async () => {
    // refetch() resets React Query's failureCount to 0, so the bounded loading
    // state has to be latched or RollPage drops the user back onto the bare
    // loading splash the moment they press Retry (issue #3429).
    const gate = deferred<RollBootstrapResponse>()
    mockedBootstrap
      .mockRejectedValueOnce(new Error('timeout of 10000ms exceeded'))
      .mockRejectedValueOnce(new Error('timeout of 10000ms exceeded'))
      .mockReturnValue(gate.promise)

    const { result } = renderWithRetry(1)

    await waitFor(() => expect(result.current.isError).toBe(true))

    let pendingRefetch!: Promise<RollBootstrapResponse>
    await act(async () => {
      pendingRefetch = result.current.refetch()
    })

    await waitFor(() => expect(result.current.isPending).toBe(true))
    expect(result.current.isRetrying).toBe(true)

    await act(async () => {
      gate.resolve(bootstrapResponse)
      await pendingRefetch
    })

    // refetch() resolves with its own result before the observer re-renders,
    // so the hook state only settles on a later tick.
    await waitFor(() => expect(result.current.data).toBe(bootstrapResponse))
    expect(result.current.isError).toBe(false)
    expect(result.current.isRetrying).toBe(false)
  })
})
