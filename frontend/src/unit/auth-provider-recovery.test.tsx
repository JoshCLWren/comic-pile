import { act, cleanup, render, waitFor } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { AuthContextValue } from '../contexts/AuthContext'
import { AuthProvider, useAuth } from '../App'
import { clearAccessToken, getAccessToken, setAccessToken } from '../services/api'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'

/** Mirrors AUTH_BOOTSTRAP_TIMEOUT_MS in App.tsx and RESUME_REQUEST_TIMEOUT_MS in ResumeRecovery.tsx, both unexported. */
const SESSION_RECOVERY_TIMEOUT_MS = 15000

let transport: ReadingListTransport
let meResponder: () => LedgerResponse | Promise<LedgerResponse>
let refreshResponder: () => LedgerResponse | Promise<LedgerResponse>

function meCalls() { return transport.calls('GET /api/v2/auth/me') }
function refreshCalls() { return transport.calls('POST /api/v2/auth/refresh') }

function meOk(username = 'first'): () => LedgerResponse {
  return () => ({ data: { username, email: `${username}@example.com` } })
}
function meStatus(status: number): () => LedgerResponse {
  return () => ({ status, data: { detail: `HTTP ${status}` } })
}
function meSequence(...steps: Array<() => LedgerResponse | Promise<LedgerResponse>>) {
  let i = 0
  meResponder = () => steps[Math.min(i++, steps.length - 1)]!()
}
function refreshOk(): LedgerResponse {
  return { data: { access_token: 'new-token', refresh_token: 'refresh-token', expires_in: 3600, token_type: 'bearer' } }
}

let auth: AuthContextValue | null = null

function Consumer() {
  auth = useAuth()
  return null
}

function renderProvider(queryClient = new QueryClient({
    defaultOptions: {
      queries: { retry: false },
      mutations: { retry: false },
    },
  })) {
  return render(
    <QueryClientProvider client={queryClient}>
      <AuthProvider>
        <Consumer />
      </AuthProvider>
    </QueryClientProvider>,
  )
}

/** Wait until the auth bootstrap has settled after a successful session. */
async function waitForAuthenticatedSettled() {
  await waitFor(() => expect(auth?.authState.isLoading).toBe(false))
  expect(transport.ledger.requests().some((r) => r.path === '/api/v2/users/me/preferences')).toBe(false)
}

beforeEach(() => {
  auth = null
  meResponder = meOk('first')
  refreshResponder = () => refreshOk()
  setAccessToken('test-token')
  delete window.__COMIC_PILE_ACCESS_TOKEN
  const handlers: HandlerMap = {
    'GET /api/v2/auth/me': () => meResponder(),
    'POST /api/v2/auth/refresh': () => refreshResponder(),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  cleanup()
  transport.restore()
  clearAccessToken()
  vi.restoreAllMocks()
  vi.useRealTimers()
  vi.unstubAllGlobals()
  expect(unhandled).toEqual([])
})

describe('AuthProvider transient recovery', () => {
  it('clears cached user data and mutations on logout and a new login', async () => {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    renderProvider(client)
    await waitFor(() => expect(auth?.isAuthenticated).toBe(true))
    const key = ['queue', 'first-user']
    client.setQueryData(key, { title: 'First user private queue' })
    client.getMutationCache().build(client, { mutationKey: ['private-write'] })

    act(() => auth!.logout())
    expect(client.getQueryData(key)).toBeUndefined()
    expect(client.getMutationCache().getAll()).toHaveLength(0)
    expect(auth?.isAuthenticated).toBe(false)

    client.setQueryData(key, { title: 'Stale data' })
    meResponder = meOk('second')
    await act(async () => auth!.login('second-token'))
    expect(auth?.user?.username).toBe('second')
    expect(client.getQueryData(key)).toBeUndefined()
  })

  it('does not let a pending session validation sign a logged-out user back in', async () => {
    let resolveUser!: (response: LedgerResponse) => void
    meResponder = () => new Promise<LedgerResponse>((resolve) => { resolveUser = resolve })
    renderProvider()
    await waitFor(() => expect(meCalls()).toHaveLength(1))
    act(() => auth!.logout())
    await act(async () => resolveUser({ data: { username: 'first', email: 'first@example.com' } }))
    expect(auth?.isAuthenticated).toBe(false)
    expect(auth?.user).toBeNull()
  })

  it('clears private cache on a logout received from another tab', async () => {
    let channel!: { onmessage: ((event: MessageEvent) => void) | null }
    class TestChannel {
      onmessage: ((event: MessageEvent) => void) | null = null
      constructor() { channel = this }
      close() {}
      postMessage() {}
    }
    vi.stubGlobal('BroadcastChannel', TestChannel)
    const client = new QueryClient()
    renderProvider(client)
    await waitFor(() => expect(auth?.isAuthenticated).toBe(true))
    client.setQueryData(['private'], 'first-user-data')
    act(() => channel.onmessage?.(new MessageEvent('message', { data: { type: 'logout' } })))
    expect(auth?.isAuthenticated).toBe(false)
    expect(client.getQueryData(['private'])).toBeUndefined()
    expect(client.getQueryCache().getAll().every(query => query.state.data === undefined)).toBe(true)
  })

  it('clears private cache when refresh definitively rejects the session', async () => {
    const client = new QueryClient()
    renderProvider(client)
    await waitFor(() => expect(auth?.isAuthenticated).toBe(true))
    client.setQueryData(['private'], 'first-user-data')
    meResponder = meStatus(401)
    refreshResponder = () => ({ status: 401, data: { detail: 'refresh rejected' } })
    await act(async () => { await auth!.revalidateSession().catch(() => undefined) })
    expect(auth?.isAuthenticated).toBe(false)
    expect(client.getQueryData(['private'])).toBeUndefined()
    expect(client.getQueryCache().getAll().every(query => query.state.data === undefined)).toBe(true)
  })

  it('retains private cache during a transient revalidation outage', async () => {
    const client = new QueryClient()
    renderProvider(client)
    await waitFor(() => expect(auth?.isAuthenticated).toBe(true))
    client.setQueryData(['private'], 'first-user-data')
    meResponder = meStatus(503)
    await act(async () => { await auth!.revalidateSession().catch(() => undefined) })
    expect(auth?.authState.status).toBe('service_unavailable')
    expect(client.getQueryData(['private'])).toBe('first-user-data')
  })

  it('rejects a previously rejected refresh without another cookie probe', async () => {
    renderProvider()
    await waitFor(() => expect(auth?.isAuthenticated).toBe(true))
    // Prime the real rejected-refresh state with a definitive refresh failure.
    meResponder = meStatus(401)
    refreshResponder = () => ({ status: 401, data: { detail: 'refresh rejected' } })
    await act(async () => { await auth!.recoverSession().catch(() => undefined) })
    await act(async () => {
      await expect(auth!.recoverSession()).rejects.toMatchObject({ response: { status: 401 } })
    })
    expect(auth?.isAuthenticated).toBe(false)
    expect(refreshCalls()).toHaveLength(1)
  })

  it.each(['success', 'failure'])('ignores a late %s from revalidation after account switching', async outcome => {
    renderProvider()
    await waitFor(() => expect(auth?.isAuthenticated).toBe(true))
    let finish!: (response: LedgerResponse) => void
    let fail!: (response: LedgerResponse) => void
    let attempts = 0
    meResponder = () => {
      attempts += 1
      if (attempts === 1) {
        return new Promise<LedgerResponse>((resolve, reject) => { finish = resolve; fail = reject })
      }
      return { data: { username: 'second', email: 'second@example.com' } }
    }
    let pending!: Promise<void>
    act(() => { pending = auth!.revalidateSession() })
    await act(async () => auth!.login('second-token'))
    await act(async () => {
      if (outcome === 'success') finish({ data: { username: 'first', email: 'first@example.com' } })
      else fail({ status: 401, data: { detail: 'HTTP 401' } })
      await pending
    })
    expect(auth?.user?.username).toBe('second')
    expect(auth?.isAuthenticated).toBe(true)
    expect(refreshCalls()).toEqual([])
  })

  it.each(['success', 'failure'])('ignores a late %s from login after logout', async outcome => {
    renderProvider()
    await waitFor(() => expect(auth?.isAuthenticated).toBe(true))
    let finish!: (response: LedgerResponse) => void
    let fail!: (response: LedgerResponse) => void
    let attempts = 0
    meResponder = () => {
      attempts += 1
      if (attempts === 1) {
        return new Promise<LedgerResponse>((resolve, reject) => { finish = resolve; fail = reject })
      }
      return { data: { username: 'second', email: 'second@example.com' } }
    }
    let pending!: Promise<void>
    act(() => { pending = auth!.login('second-token') })
    await waitFor(() => expect(meCalls().length).toBeGreaterThanOrEqual(2))
    act(() => auth!.logout())
    await act(async () => {
      if (outcome === 'success') finish({ data: { username: 'second', email: 'second@example.com' } })
      else fail({ status: 503, data: { detail: 'HTTP 503' } })
      await pending
    })
    expect(auth?.user).toBeNull()
    expect(auth?.authState.status).toBe('unauthenticated')
  })

  it.each(['success', 'failure'])('ignores a late refresh %s after logout', async outcome => {
    renderProvider()
    await waitFor(() => expect(auth?.isAuthenticated).toBe(true))
    let finish!: (response: LedgerResponse) => void
    let fail!: (response: LedgerResponse) => void
    refreshResponder = () => new Promise<LedgerResponse>((resolve, reject) => { finish = resolve; fail = reject })
    let pending!: Promise<void>
    meResponder = meStatus(401)
    act(() => { pending = auth!.recoverSession() })
    await waitFor(() => expect(refreshCalls()).toHaveLength(1))
    act(() => auth!.logout())
    const requestsAtLogout = meCalls().length
    await act(async () => {
      if (outcome === 'success') finish({ data: { access_token: 'old-account-token', refresh_token: 'r', expires_in: 3600, token_type: 'bearer' } })
      else fail({ status: 401, data: { detail: 'HTTP 401' } })
      await pending
    })
    expect(auth?.isAuthenticated).toBe(false)
    expect(auth?.user).toBeNull()
    expect(meCalls()).toHaveLength(requestsAtLogout)
  })

  it('keeps bootstrap in recovery after a transient network failure and authenticates on retry', async () => {
    vi.useFakeTimers()
    // First call fails with network error, second succeeds
    meSequence(
      () => { throw Object.assign(new Error('network timeout'), { isAxiosError: true, code: 'ERR_NETWORK' }) },
      meOk('reader'),
    )

    renderProvider()

    // Flush the initial bootstrap attempt: network failure -> degraded state
    // with a bounded exponential-backoff retry scheduled.
    // NOTE: waitFor cannot be used with fake timers (its polling timers never
    // fire), so the retry is driven deterministically with timer advancement.
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0)
    })
    expect(auth?.authState.status).toBe('network_error')

    // Fire the scheduled backoff retry (attempt-1 delay is ~1000-1100ms) and
    // flush the recovery chain through to the authenticated state.
    await act(async () => {
      await vi.advanceTimersByTimeAsync(5000)
    })
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0)
    })

    expect(auth?.authState.status).toBe('authenticated')
    expect(auth?.authState.isLoading).toBe(false)
    expect(getAccessToken()).toBe('test-token')
    expect(meCalls()).toHaveLength(2)
    expect(meCalls().at(-1)?.path).toBe('/api/v2/auth/me')
    expect(transport.ledger.requests().some((r) => r.path === '/api/v2/users/me/preferences')).toBe(false)
  })

  it('logs out when explicit recovery proves the persistent session is invalid', async () => {
    meSequence(meOk('reader'))
    renderProvider()
    await waitFor(() => expect(auth?.authState.status).toBe('authenticated'))
    await waitForAuthenticatedSettled()

    meResponder = meStatus(401)
    refreshResponder = () => ({ status: 401, data: { detail: 'refresh rejected' } })
    await act(async () => {
      await expect(auth!.recoverSession(SESSION_RECOVERY_TIMEOUT_MS)).rejects.toMatchObject({ response: { status: 401 } })
    })

    expect(auth?.authState.status).toBe('unauthenticated')
    expect(getAccessToken()).toBeNull()
  })

  it('transitions to degraded state when explicit recovery hits a transient server failure', async () => {
    meSequence(meOk('reader'))
    renderProvider()
    await waitFor(() => expect(auth?.authState.status).toBe('authenticated'))
    await waitForAuthenticatedSettled()

    // /auth/me fails with 503 -- recovery must not rotate the refresh token
    meResponder = meStatus(503)
    await act(async () => {
      await expect(auth!.recoverSession(SESSION_RECOVERY_TIMEOUT_MS)).rejects.toMatchObject({ response: { status: 503 } })
    })

    // Transient /auth/me failure does not rotate the refresh token
    expect(auth?.authState.status).toBe('service_unavailable')
    expect(refreshCalls()).toEqual([])
    expect(getAccessToken()).toBe('test-token')
    // User should still have access to content (ProtectedRoute allows degraded states)
    expect(auth?.authState.user).toEqual({ username: 'reader', email: 'reader@example.com' })
  })

  it('silently recovers the bootstrap session when the access token is rejected', async () => {
    setAccessToken('stale-token')
    meSequence(meStatus(401), meOk('reader'))
    refreshResponder = () => refreshOk()

    renderProvider()
    await waitFor(() => expect(auth?.authState.status).toBe('authenticated'))
    await waitForAuthenticatedSettled()

    expect(auth?.authState.isLoading).toBe(false)
    expect(getAccessToken()).toBe('new-token')
    expect(refreshCalls()).toHaveLength(1)
  })

  it('only shows the login screen when silent recovery also fails', async () => {
    setAccessToken('stale-token')
    meResponder = meStatus(401)
    refreshResponder = () => ({ status: 401, data: { detail: 'refresh rejected' } })

    renderProvider()
    await waitFor(() => expect(auth?.authState.status).toBe('unauthenticated'))

    expect(auth?.authState.isLoading).toBe(false)
    expect(getAccessToken()).toBeNull()
  })

  it('clears a stale access token without probing refresh when the cookie session is already rejected', async () => {
    setAccessToken('stale-token')
    // Prime the real rejected-refresh state with a definitive refresh failure.
    meResponder = meStatus(401)
    refreshResponder = () => ({ status: 401, data: { detail: 'refresh rejected' } })
    const priming = renderProvider()
    await waitFor(() => expect(auth?.authState.status).toBe('unauthenticated'))
    priming.unmount()
    const refreshesAfterPriming = refreshCalls().length

    // Stored-token write only: setAccessToken would reset the rejected flag.
    localStorage.setItem('auth_token', 'stale-token')
    renderProvider()
    await waitFor(() => expect(auth?.authState.status).toBe('unauthenticated'))

    expect(refreshCalls()).toHaveLength(refreshesAfterPriming)
    expect(getAccessToken()).toBeNull()
  })

  it('revalidates silently before logging the user out on resume', async () => {
    meSequence(meOk('reader'))
    renderProvider()
    await waitFor(() => expect(auth?.authState.status).toBe('authenticated'))
    await waitForAuthenticatedSettled()

    meSequence(meStatus(401), meOk('reader'))
    refreshResponder = () => refreshOk()

    await act(async () => {
      await auth!.revalidateSession(SESSION_RECOVERY_TIMEOUT_MS)
    })

    expect(auth?.authState.status).toBe('authenticated')
    expect(getAccessToken()).toBe('new-token')
  })

  it('transient 503 on /auth/me recovers without a refresh call and keeps the session', async () => {
    meSequence(meOk('reader'))
    renderProvider()
    await waitFor(() => expect(auth?.authState.status).toBe('authenticated'))
    await waitForAuthenticatedSettled()

    // /auth/me returns 503 -- recovery must retry /auth/me, not rotate the refresh token
    meResponder = meStatus(503)
    await act(async () => {
      await expect(auth!.recoverSession(SESSION_RECOVERY_TIMEOUT_MS)).rejects.toMatchObject({ response: { status: 503 } })
    })

    expect(auth?.authState.status).toBe('service_unavailable')
    expect(refreshCalls()).toEqual([])
    expect(getAccessToken()).toBe('test-token')
    expect(auth?.authState.user).toEqual({ username: 'reader', email: 'reader@example.com' })
  })

  it('expired token uses one coalesced refresh then retries /auth/me on success', async () => {
    meSequence(meOk('reader'))
    renderProvider()
    await waitFor(() => expect(auth?.authState.status).toBe('authenticated'))
    await waitForAuthenticatedSettled()

    // /auth/me returns 401 (expired token), then refresh succeeds, then /auth/me succeeds
    meSequence(meStatus(401), meOk('reader'))
    refreshResponder = () => refreshOk()

    await act(async () => {
      await auth!.recoverSession(SESSION_RECOVERY_TIMEOUT_MS)
    })

    expect(auth?.authState.status).toBe('authenticated')
    expect(auth?.authState.user).toEqual({ username: 'reader', email: 'reader@example.com' })
    expect(refreshCalls()).toHaveLength(1)
    expect(getAccessToken()).toBe('new-token')
    expect(getAccessToken()).not.toBeNull()
  })

  it('refresh failing with 503 does not clear a valid access token', async () => {
    meSequence(meOk('reader'))
    renderProvider()
    await waitFor(() => expect(auth?.authState.status).toBe('authenticated'))
    await waitForAuthenticatedSettled()

    // /auth/me returns 401 (expired), refresh fails with 503 (transient)
    meResponder = meStatus(401)
    refreshResponder = () => ({ status: 503, data: { detail: 'refresh unavailable' } })

    await act(async () => {
      await expect(auth!.recoverSession(SESSION_RECOVERY_TIMEOUT_MS)).rejects.toMatchObject({ response: { status: 503 } })
    })

    expect(auth?.authState.status).toBe('service_unavailable')
    expect(getAccessToken()).toBe('test-token')
    expect(auth?.authState.user).toEqual({ username: 'reader', email: 'reader@example.com' })
  })

  it('rapid concurrent recoverSession calls share one in-flight /auth/me validation', async () => {
    meSequence(meOk('reader'))
    renderProvider()
    await waitFor(() => expect(auth?.authState.status).toBe('authenticated'))
    await waitForAuthenticatedSettled()

    // Both /auth/me calls resolve with the same user; the second call should
    // reuse the single in-flight recovery promise, not start a second validation.
    let resolveFirst!: (response: LedgerResponse) => void
    const sharedRequest = new Promise<LedgerResponse>(resolve => {
      resolveFirst = resolve
    })
    meResponder = () => sharedRequest

    const first = auth!.recoverSession(SESSION_RECOVERY_TIMEOUT_MS)
    const second = auth!.recoverSession(SESSION_RECOVERY_TIMEOUT_MS)

    await act(async () => {
      resolveFirst({ data: { username: 'reader', email: 'reader@example.com' } })
      await first
    })

    // The second call reuses the same promise; it resolves without a second /auth/me.
    await act(async () => {
      await second
    })

    expect(meCalls()).toHaveLength(2) // 1 bootstrap + 1 recovery /auth/me
    expect(auth?.authState.status).toBe('authenticated')
  })
})
