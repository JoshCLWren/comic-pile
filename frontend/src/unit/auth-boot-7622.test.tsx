import { act, cleanup, render, waitFor } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { AuthContextValue } from '../contexts/AuthContext'
import { AuthProvider, useAuth } from '../App'
import { clearAccessToken, setAccessToken } from '../services/api'
import type { AccessTokenClaims } from '../services/authCookies'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'

/**
 * Boot request accounting for #7622.
 *
 * - cookieless: zero auth requests
 * - signed in: one /auth/me, no refresh
 * - expired access token: one refresh before /auth/me, no 401 probe
 * - cookie-only session: one refresh before /auth/me, no 401 probe
 * - dead session: exactly one cycle, and no re-entry afterwards
 * - concurrent recovery: one in-flight /auth/me
 */
const SESSION_HINT_COOKIE = 'cp_session'
/** Mirrors AUTH_BOOTSTRAP_TIMEOUT_MS in App.tsx, which is not exported. */
const SESSION_RECOVERY_TIMEOUT_MS = 15000
const READER = { username: 'reader', email: 'reader@example.com' }

let transport: ReadingListTransport
let meResponder: () => LedgerResponse | Promise<LedgerResponse>
let refreshResponder: () => LedgerResponse | Promise<LedgerResponse>
let auth: AuthContextValue | null = null

function meCalls() { return transport.calls('GET /api/v2/auth/me') }
function refreshCalls() { return transport.calls('POST /api/v2/auth/refresh') }

function meOk(): LedgerResponse {
  return { data: READER }
}
function refreshOk(): LedgerResponse {
  return { data: { access_token: 'new-token', refresh_token: 'refresh-token', expires_in: 3600, token_type: 'bearer' } }
}
function rejected(): LedgerResponse {
  return { status: 401, data: { detail: 'Not authenticated' } }
}

/**
 * Fixed epoch for token fixtures. The app compares `exp` with the real clock,
 * and these tokens are only ever decoded client-side, so a constant base keeps
 * "already expired" deterministic without reading the wall clock in the test.
 */
const FIXED_EPOCH_SECONDS = 1_700_000_000

/** A JWT-shaped token that expired `secondsAgo` before the fixed epoch. */
function tokenExpiredSecondsAgo(secondsAgo: number): string {
  const encode = (value: AccessTokenClaims) =>
    btoa(JSON.stringify(value)).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '')
  return `${encode({ alg: 'none', typ: 'JWT' })}.${encode({
    sub: 'reader',
    exp: FIXED_EPOCH_SECONDS - secondsAgo,
  })}.signature`
}

function setSessionHint(present: boolean): void {
  document.cookie = present
    ? `${SESSION_HINT_COOKIE}=1; Path=/; SameSite=Lax`
    : `${SESSION_HINT_COOKIE}=; Path=/; Max-Age=0`
}

function Consumer() {
  auth = useAuth()
  return null
}

function renderProvider() {
  return render(
    <QueryClientProvider
      client={new QueryClient({
        defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
      })}
    >
      <AuthProvider>
        <Consumer />
      </AuthProvider>
    </QueryClientProvider>,
  )
}

beforeEach(() => {
  auth = null
  meResponder = meOk
  refreshResponder = refreshOk
  setSessionHint(false)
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
  setSessionHint(false)
  vi.restoreAllMocks()
  vi.useRealTimers()
  expect(unhandled).toEqual([])
})

describe('auth boot request counts (#7622)', () => {
  it('makes zero auth requests for a cookieless visitor', async () => {
    clearAccessToken()
    localStorage.clear()

    renderProvider()
    await waitFor(() => expect(auth?.authState.isLoading).toBe(false))

    expect(auth?.authState.status).toBe('unauthenticated')
    expect(meCalls()).toEqual([])
    expect(refreshCalls()).toEqual([])
  })

  it.each(['', '0', '%'])('treats an unissued session hint %j as a guest without probing', async value => {
    clearAccessToken()
    document.cookie = `cp_session=${value}; Path=/`
    await act(async () => { renderProvider() })
    expect(meCalls()).toEqual([])
    expect(refreshCalls()).toEqual([])
    expect(auth?.authState.status).toBe('unauthenticated')
  })

  it('validates a signed-in cold open with one /auth/me and no refresh', async () => {
    renderProvider()
    await waitFor(() => expect(auth?.authState.status).toBe('authenticated'))

    expect(meCalls()).toHaveLength(1)
    expect(refreshCalls()).toEqual([])
    expect(auth?.user).toEqual(READER)
  })

  it.each([
    ['an expired access token', tokenExpiredSecondsAgo(60)],
    ['a cookie-only session', null],
  ])('refreshes %s before /auth/me instead of paying a 401', async (_scenario, token) => {
    setAccessToken(token)
    setSessionHint(true)

    renderProvider()
    await waitFor(() => expect(auth?.authState.status).toBe('authenticated'))

    expect(refreshCalls()).toHaveLength(1)
    expect(meCalls()).toHaveLength(1)
    expect(
      transport.ledger.requests()
        .map(request => request.url)
        .filter(url => url.includes('/api/v2/auth/')),
    ).toEqual(['POST /api/v2/auth/refresh', 'GET /api/v2/auth/me'])
  })

  it.each([
    ['an expired access token', tokenExpiredSecondsAgo(60)],
    ['a cookie-only session', null],
  ])('treats a refresh 401 for %s as terminal: one cycle and no re-entry', async (_scenario, token) => {
    setAccessToken(token)
    setSessionHint(true)
    refreshResponder = rejected

    vi.useFakeTimers()
    renderProvider()
    await act(async () => { await vi.runAllTimersAsync() })
    expect(auth?.authState.status).toBe('unauthenticated')

    expect(refreshCalls()).toHaveLength(1)
    expect(meCalls()).toEqual([])

    await act(async () => {
      await auth!.revalidateSession(SESSION_RECOVERY_TIMEOUT_MS).catch(() => undefined)
    })
    expect(refreshCalls()).toHaveLength(1)
    expect(meCalls()).toEqual([])

    // No automatic retry exists for a terminal refresh: 30 simulated seconds
    // must not produce another auth call.
    await act(async () => { await vi.advanceTimersByTimeAsync(30_000) })
    expect(refreshCalls()).toHaveLength(1)
    expect(meCalls()).toEqual([])
  })

  it('ends a dead stored-token session after one me/refresh cycle', async () => {
    setAccessToken('opaque-token')
    meResponder = rejected
    refreshResponder = rejected

    renderProvider()
    await waitFor(() => expect(auth?.authState.status).toBe('unauthenticated'))

    expect(meCalls()).toHaveLength(1)
    expect(refreshCalls()).toHaveLength(1)
    expect(auth?.authState.retryCount).toBe(0)
  })

  it('shares one in-flight /auth/me across concurrent recovery callers', async () => {
    let resolveMe!: (response: LedgerResponse) => void
    meResponder = () => new Promise<LedgerResponse>(resolve => { resolveMe = resolve })

    renderProvider()
    await waitFor(() => expect(meCalls()).toHaveLength(1))

    const joined = auth!.recoverSession(SESSION_RECOVERY_TIMEOUT_MS)
    const joinedAgain = auth!.recoverSession(SESSION_RECOVERY_TIMEOUT_MS)
    await act(async () => {
      resolveMe({ data: READER })
      await Promise.all([joined, joinedAgain])
    })

    expect(meCalls()).toHaveLength(1)
    expect(auth?.authState.status).toBe('authenticated')
  })
})
