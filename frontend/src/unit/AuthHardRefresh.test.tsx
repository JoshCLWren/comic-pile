import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest'
import { act, render, waitFor } from '../test/renderWithQueryClient'
import { useEffect } from 'react'
import { AxiosError, type AxiosAdapter } from 'axios'
import { AuthProvider, useAuth, type AuthContextValue } from '../App'
import api, { getAccessToken, setAccessToken } from '../services/api'
import type { ApiRequestConfig } from '../services/httpClient'
import { installNetworkLedger, type HandlerMap, type NetworkLedger } from '../test/network-budget/requestLedger'

/** Mirrors AUTH_BOOTSTRAP_TIMEOUT_MS in App.tsx, which is not exported. */
const AUTH_BOOTSTRAP_TIMEOUT_MS = 15000
const ME = 'GET /api/v2/auth/me'
const testUser = { username: 'testuser', email: 'test@example.com' }
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let handlers: HandlerMap
/** Timeout and auth-skip flags of every `/auth/me` request the provider sent. */
let meRequests: Array<{
  timeout: number | undefined
  skipAuthRedirect: boolean | undefined
  skipAuthRefresh: boolean | undefined
}>

function meReads() {
  return ledger.requests().filter(request => `${request.method} ${request.path}` === ME)
}

let authState: AuthContextValue | null = null

function AuthStateProbe() {
  const auth = useAuth()

  useEffect(() => {
    authState = auth
  }, [auth])

  return null
}

describe('hard refresh session bootstrap', () => {
  beforeEach(() => {
    authState = null
    setAccessToken(null)
    delete window.__COMIC_PILE_ACCESS_TOKEN
    meRequests = []
    handlers = {
      [ME]: () => ({ data: testUser }),
      'POST /api/v2/auth/refresh': () => ({
        data: { access_token: 'refreshed-access-token', refresh_token: 'refreshed-refresh-token' },
      }),
    }
    ledger = installNetworkLedger(api, { handlers })
    // SAFETY: the ledger installs an axios adapter on the client it is given.
    const ledgerAdapter = api.defaults.adapter as AxiosAdapter
    api.defaults.adapter = config => {
      if (config.url === '/v2/auth/me') {
        const requestConfig: ApiRequestConfig = config
        meRequests.push({
          timeout: requestConfig.timeout,
          skipAuthRedirect: requestConfig.skipAuthRedirect,
          skipAuthRefresh: requestConfig.skipAuthRefresh,
        })
      }
      return ledgerAdapter(config)
    }
    vi.stubGlobal('BroadcastChannel', undefined)
  })

  afterEach(() => {
    expect(ledger.unhandled()).toEqual([])
    api.defaults.adapter = originalAdapter
    setAccessToken(null)
    document.cookie = 'cp_session=; Path=/; Max-Age=0'
    window.history.replaceState({}, '', '/')
    vi.unstubAllGlobals()
  })

  test('validates a refresh-cookie session on a protected-route hard reload', async () => {
    window.history.replaceState({}, '', '/queue')
    // A refresh-cookie session carries the readable hint the server sets
    // beside the HttpOnly cookie; without it a cold boot is a cookieless guest.
    document.cookie = 'cp_session=1; Path=/'

    render(
      <AuthProvider>
        <AuthStateProbe />
      </AuthProvider>,
    )

    await waitFor(() => {
      expect(authState?.isAuthenticated).toBe(true)
    })
    expect(meReads()).toHaveLength(1)
    expect(meRequests).toEqual([{ timeout: AUTH_BOOTSTRAP_TIMEOUT_MS, skipAuthRedirect: true, skipAuthRefresh: true }])
  })

  test('preserves the authenticated screen when resume validation is temporarily unavailable', async () => {
    window.history.replaceState({}, '', '/queue')
    setAccessToken('preserved-access-token')

    render(
      <AuthProvider>
        <AuthStateProbe />
      </AuthProvider>,
    )

    await waitFor(() => {
      expect(authState?.isAuthenticated).toBe(true)
    })
    const accessTokenBeforeRevalidation = getAccessToken()

    handlers[ME] = () => {
      throw new AxiosError('cold server timeout', AxiosError.ECONNABORTED)
    }

    await expect(
      act(async () => {
        await authState?.revalidateSession(8000)
      }),
    ).rejects.toThrow('cold server timeout')

    expect(authState?.isAuthenticated).toBe(true)
    expect(authState?.user?.username).toBe('testuser')
    expect(getAccessToken()).toBe(accessTokenBeforeRevalidation)
    expect(window.location.pathname).toBe('/queue')
  })

  test('still skips the anonymous probe on the login page', async () => {
    window.history.replaceState({}, '', '/login')

    render(
      <AuthProvider>
        <AuthStateProbe />
      </AuthProvider>,
    )

    await waitFor(() => {
      expect(authState?.isLoading).toBe(false)
    })
    expect(authState?.isAuthenticated).toBe(false)
    expect(ledger.requests()).toEqual([])
  })

  test('still skips the anonymous probe on the register page', async () => {
    window.history.replaceState({}, '', '/register')

    render(
      <AuthProvider>
        <AuthStateProbe />
      </AuthProvider>,
    )

    await waitFor(() => {
      expect(authState?.isLoading).toBe(false)
    })
    expect(authState?.isAuthenticated).toBe(false)
    expect(ledger.requests()).toEqual([])
  })
})
