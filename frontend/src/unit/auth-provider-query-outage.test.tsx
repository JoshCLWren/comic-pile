import { act, render, waitFor } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { AuthContextValue } from '../contexts/AuthContext'
import { resetQueryRetryBudget, getQueryRetryBudgetSnapshot } from '../query/outageRetryBudget'
import { AuthProvider, useAuth } from '../App'
import api, { clearAccessToken, setAccessToken } from '../services/api'
import {
  installNetworkLedger,
  type LedgerResponse,
  type NetworkLedger,
} from '../test/network-budget/requestLedger'

/**
 * The real API client and cache effects run against a network ledger. A 503
 * from the auth bootstrap is a real server response, and the resume after the
 * outage is observed as the query client's refetch of failed active queries.
 */
const AUTH_ME = 'GET /api/v2/auth/me'
const READER = { username: 'reader', email: 'reader@example.com' }

const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let authReplies: LedgerResponse[]
let auth: AuthContextValue | null = null

function Consumer() {
  auth = useAuth()
  return null
}

function renderProvider(client: QueryClient) {
  return render(
    <QueryClientProvider client={client}>
      <AuthProvider>
        <Consumer />
      </AuthProvider>
    </QueryClientProvider>,
  )
}

function authBootstraps(): number {
  return ledger.requests().filter((request) => `${request.method} ${request.path}` === AUTH_ME).length
}

async function flushTimers(ms: number): Promise<void> {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms)
  })
}

describe('AuthProvider query outage coordination (#4271)', () => {
  beforeEach(() => {
    auth = null
    authReplies = []
    resetQueryRetryBudget()
    delete window.__COMIC_PILE_ACCESS_TOKEN
    setAccessToken('test-token')
    ledger = installNetworkLedger(api, {
      handlers: {
        [AUTH_ME]: () => authReplies.shift() ?? { data: READER },
      },
    })
  })

  afterEach(() => {
    vi.useRealTimers()
    expect(ledger.unhandled().filter((request) => request !== 'GET /api/v2/auth/csrf')).toEqual([])
    api.defaults.adapter = originalAdapter
    clearAccessToken()
  })

  it('suppresses query retries while degraded and resumes them once after auth recovery', async () => {
    vi.useFakeTimers()
    authReplies.push({ status: 503, data: { detail: 'Service unavailable' } })

    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const refetchSpy = vi.spyOn(client, 'refetchQueries')
    renderProvider(client)

    await flushTimers(0)
    expect(auth?.authState.status).toBe('service_unavailable')
    expect(getQueryRetryBudgetSnapshot().authDegraded).toBe(true)
    expect(refetchSpy).not.toHaveBeenCalled()

    // The bounded auth bootstrap retry succeeds and marks the app healthy.
    await flushTimers(5_000)
    await flushTimers(0)

    expect(auth?.authState.status).toBe('authenticated')
    expect(authBootstraps()).toBe(2)
    expect(getQueryRetryBudgetSnapshot().authDegraded).toBe(false)
    expect(refetchSpy).toHaveBeenCalledTimes(1)
    expect(refetchSpy).toHaveBeenCalledWith(
      expect.objectContaining({ type: 'active' }),
      { cancelRefetch: false },
    )
  })

  it('does not resume queries on an ordinary authenticated bootstrap', async () => {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const refetchSpy = vi.spyOn(client, 'refetchQueries')
    renderProvider(client)

    await waitFor(() => expect(auth?.authState.status).toBe('authenticated'))
    expect(authBootstraps()).toBe(1)
    expect(refetchSpy).not.toHaveBeenCalled()
    expect(getQueryRetryBudgetSnapshot().authDegraded).toBe(false)
  })
})
