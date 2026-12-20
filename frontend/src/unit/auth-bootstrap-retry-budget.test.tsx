import { StrictMode } from 'react'
import { act, render } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { AxiosError, type AxiosResponse, type InternalAxiosRequestConfig } from 'axios'
import type { AuthContextValue } from '../contexts/AuthContext'
import { AuthProvider, useAuth } from '../App'
import api, { getAccessToken, setAccessToken } from '../services/api'

/**
 * Transport-level request accounting for one page load (#4269).
 *
 * These assertions count the real `/v2/auth/me` calls issued by the mounted
 * AuthProvider; they never mock the retry counter itself.
 *
 * - healthy session: exactly 1 request
 * - persistent 503/network outage: 1 initial + 5 automatic retries, then zero
 * - manual "Try again" while a retry is pending: 1 request beyond the initial
 *   probe, with no late duplicate from the cancelled timer
 * - logout/account switch: 0 requests after the session generation changes
 * - StrictMode: 1 initial request, not one per simulated effect mount
 *
 * Measured transport calls per single page load (`/v2/auth/me` transport
 * invocations counted by this harness, `Math.random` pinned to 0, 91 simulated
 * seconds after load):
 *
 * | scenario                                   | before (main) | after |
 * | ------------------------------------------ | ------------- | ----- |
 * | healthy load                               | 1             | 1     |
 * | persistent 503 until the budget is spent   | 6             | 6     |
 * | "Try again" succeeds mid-outage            | 3             | 2     |
 * | "Try again" fails mid-outage               | 7             | 2     |
 * | logout during outage                       | 1             | 1     |
 * | account switch during outage               | 2             | 2     |
 * | StrictMode healthy load                    | 1             | 1     |
 * | StrictMode persistent 503                  | 6             | 6     |
 *
 * The reduction is a request-count reduction, not a wall-clock claim: each
 * cancelled late timer removes one `/v2/auth/me` Vercel Function invocation
 * (and its token/user DB read) that previously fired after recovery or after a
 * manual attempt had already taken ownership. Fewer invocations mean less
 * Active CPU and fewer cold-start opportunities per page load; this harness
 * does not measure Vercel-attributed CPU directly.
 */
type User = { username: string; email: string }
/** One answer for an `/auth/me` read: a user, an HTTP failure, a transport failure or a held reply. */
type MeAnswer =
  | { kind: 'user'; user: User }
  | { kind: 'status'; status: number }
  | { kind: 'network' }
  | { kind: 'held'; user: Promise<User> }

const reader: User = { username: 'reader', email: 'reader@example.com' }
const originalAdapter = api.defaults.adapter
/** `METHOD url` of every request the provider sent. */
let calls: string[]
/** Answers for successive `/auth/me` reads; the last one repeats. */
let meAnswers: MeAnswer[]

function answerMe(...answers: MeAnswer[]) {
  meAnswers = answers
}

const signedIn = (user: User): MeAnswer => ({ kind: 'user', user })
const failing = (status: number): MeAnswer => ({ kind: 'status', status })
const networkDown: MeAnswer = { kind: 'network' }
const held = (user: Promise<User>): MeAnswer => ({ kind: 'held', user })

function reply(config: InternalAxiosRequestConfig, status: number, data: unknown): AxiosResponse {
  const response = { status, data, statusText: String(status), headers: {}, config }
  if (status >= 400) {
    throw new AxiosError(`HTTP ${status}`, 'ERR_BAD_RESPONSE', config, undefined, response)
  }
  return response
}

async function transport(config: InternalAxiosRequestConfig): Promise<AxiosResponse> {
  calls.push(`${config.method} ${config.url}`)
  if (config.url === '/v2/auth/refresh') return reply(config, 401, { detail: 'refresh rejected' })
  if (config.url !== '/v2/auth/me') throw new Error(`Unexpected request: ${config.method} ${config.url}`)
  const next = meAnswers.length > 1 ? meAnswers.shift() : meAnswers[0]
  if (next === undefined) throw new Error('No /v2/auth/me answer queued')
  switch (next.kind) {
    case 'network':
      throw new AxiosError('transport down', AxiosError.ERR_NETWORK, config)
    case 'status':
      return reply(config, next.status, { detail: `status ${next.status}` })
    case 'held':
      return reply(config, 200, await next.user)
    case 'user':
      return reply(config, 200, next.user)
  }
}

let auth: AuthContextValue | null = null

function Consumer() {
  auth = useAuth()
  return null
}

function renderProvider() {
  return render(
    <QueryClientProvider
      client={new QueryClient({
        defaultOptions: {
          queries: { retry: false },
          mutations: { retry: false },
        },
      })}
    >
      <AuthProvider>
        <Consumer />
      </AuthProvider>
    </QueryClientProvider>,
  )
}

function renderStrictProvider() {
  return render(
    <StrictMode>
      <QueryClientProvider
        client={new QueryClient({
          defaultOptions: {
            queries: { retry: false },
            mutations: { retry: false },
          },
        })}
      >
        <AuthProvider>
          <Consumer />
        </AuthProvider>
      </QueryClientProvider>
    </StrictMode>,
  )
}

function authMeCalls() {
  return calls.filter(call => call === 'get /v2/auth/me')
}

async function flushTimers(milliseconds = 0): Promise<void> {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(milliseconds)
  })
}

describe('auth bootstrap retry budget (#4269)', () => {
  beforeEach(() => {
    auth = null
    calls = []
    answerMe(signedIn(reader))
    delete window.__COMIC_PILE_ACCESS_TOKEN
    setAccessToken('test-token')
    api.defaults.adapter = transport
  })

  afterEach(() => {
    api.defaults.adapter = originalAdapter
    setAccessToken(null)
    vi.useRealTimers()
    vi.unstubAllGlobals()
    vi.restoreAllMocks()
  })

  it('caps a persistent 503 at one initial attempt plus five retries on the intended backoff ordinals', async () => {
    vi.useFakeTimers()
    // Remove jitter so each base delay is exact and an attempt zero / 500ms
    // retry cannot hide behind the 1s jitter window.
    vi.spyOn(Math, 'random').mockReturnValue(0)
    answerMe(failing(503))

    renderProvider()
    await flushTimers(0)

    expect(auth?.authState.status).toBe('service_unavailable')
    expect(authMeCalls()).toHaveLength(1)
    expect(auth?.authState.retryCount).toBe(1)
    expect(getAccessToken()).toBe('test-token')

    // No attempt-zero / 500ms retry: the first retry is the full 1s base delay.
    await flushTimers(500)
    expect(authMeCalls()).toHaveLength(1)
    await flushTimers(499)
    expect(authMeCalls()).toHaveLength(1)
    await flushTimers(1)
    expect(authMeCalls()).toHaveLength(2)

    const retryDelays = [2000, 4000, 8000, 16000]
    for (const [index, delay] of retryDelays.entries()) {
      // The next attempt must not arrive early.
      await flushTimers(delay - 1)
      expect(authMeCalls()).toHaveLength(index + 2)
      await flushTimers(1)
      expect(authMeCalls()).toHaveLength(index + 3)
    }

    expect(authMeCalls()).toHaveLength(6)
    expect(auth?.authState.retryCount).toBe(5)
    expect(auth?.authState.status).toBe('service_unavailable')
    expect(getAccessToken()).toBe('test-token')

    // Once the budget is exhausted there is no timer left to poll forever.
    await flushTimers(60000)
    expect(authMeCalls()).toHaveLength(6)
    expect(auth?.authState.status).toBe('service_unavailable')
  }, 15000)

  it('applies the same bounded automatic budget to a persistent network failure', async () => {
    vi.useFakeTimers()
    vi.spyOn(Math, 'random').mockReturnValue(0)
    answerMe(networkDown)

    renderProvider()
    await flushTimers(0)
    expect(auth?.authState.status).toBe('network_error')
    expect(authMeCalls()).toHaveLength(1)

    await flushTimers(31000)
    expect(authMeCalls()).toHaveLength(6)
    expect(auth?.authState.retryCount).toBe(5)
    expect(auth?.authState.status).toBe('network_error')
    expect(getAccessToken()).toBe('test-token')

    await flushTimers(60000)
    expect(authMeCalls()).toHaveLength(6)
  }, 15000)

  it('lets one manual retry cancel a pending retry and never issues a late duplicate', async () => {
    vi.useFakeTimers()
    vi.spyOn(Math, 'random').mockReturnValue(0)
    answerMe(failing(503), signedIn(reader))

    renderProvider()
    await flushTimers(0)
    expect(auth?.authState.status).toBe('service_unavailable')
    expect(authMeCalls()).toHaveLength(1)

    await act(async () => {
      await auth!.retryAuth()
    })

    expect(auth?.authState.status).toBe('authenticated')
    expect(authMeCalls()).toHaveLength(2)

    await flushTimers(60000)
    expect(authMeCalls()).toHaveLength(2)
    expect(auth?.authState.status).toBe('authenticated')
  }, 15000)

  it('joins an in-flight bootstrap probe when "Try again" is clicked instead of probing twice', async () => {
    vi.useFakeTimers()
    let resolveBootstrap!: (user: User) => void
    answerMe(held(new Promise<User>(resolve => { resolveBootstrap = resolve })), signedIn(reader))

    renderProvider()
    await flushTimers(0)
    expect(authMeCalls()).toHaveLength(1)

    let manualRetry!: Promise<void>
    act(() => {
      manualRetry = auth!.retryAuth()
    })
    await flushTimers(0)
    expect(authMeCalls()).toHaveLength(1)

    await act(async () => {
      resolveBootstrap({ username: 'reader', email: 'reader@example.com' })
      await manualRetry
    })

    expect(auth?.authState.status).toBe('authenticated')
    expect(authMeCalls()).toHaveLength(1)

    await flushTimers(60000)
    expect(authMeCalls()).toHaveLength(1)
  }, 15000)

  it('keeps manual recovery ownership after a failed manual attempt', async () => {
    vi.useFakeTimers()
    vi.spyOn(Math, 'random').mockReturnValue(0)
    answerMe(failing(503))

    renderProvider()
    await flushTimers(0)
    expect(authMeCalls()).toHaveLength(1)

    await act(async () => {
      await expect(auth!.retryAuth()).rejects.toMatchObject({ response: { status: 503 } })
    })
    expect(authMeCalls()).toHaveLength(2)
    expect(auth?.authState.status).toBe('service_unavailable')

    await flushTimers(60000)
    // The cancelled automatic timer must not resurrect itself after the manual
    // attempt, and it must not run concurrently with it.
    expect(authMeCalls()).toHaveLength(2)
  }, 15000)

  it('cancels a scheduled retry on logout and ignores late work', async () => {
    vi.useFakeTimers()
    vi.spyOn(Math, 'random').mockReturnValue(0)
    answerMe(failing(503))

    renderProvider()
    await flushTimers(0)
    expect(auth?.authState.status).toBe('service_unavailable')
    expect(authMeCalls()).toHaveLength(1)

    act(() => auth!.logout())
    expect(auth?.authState.status).toBe('unauthenticated')
    expect(auth?.user).toBeNull()

    await flushTimers(60000)
    expect(authMeCalls()).toHaveLength(1)
    expect(auth?.authState.status).toBe('unauthenticated')
  }, 15000)

  it('cancels an old session generation retry when the account changes', async () => {
    vi.useFakeTimers()
    vi.spyOn(Math, 'random').mockReturnValue(0)
    answerMe(failing(503), signedIn({ username: 'second', email: 'second@example.com' }))

    renderProvider()
    await flushTimers(0)
    expect(auth?.authState.status).toBe('service_unavailable')
    expect(authMeCalls()).toHaveLength(1)

    await act(async () => {
      await auth!.login('second-token')
    })

    expect(auth?.authState.status).toBe('authenticated')
    expect(auth?.user?.username).toBe('second')
    expect(authMeCalls()).toHaveLength(2)

    await flushTimers(60000)
    expect(authMeCalls()).toHaveLength(2)
    expect(auth?.user?.username).toBe('second')
  }, 15000)

  it('cancels the pending bootstrap retry when a later revalidation succeeds', async () => {
    vi.useFakeTimers()
    vi.spyOn(Math, 'random').mockReturnValue(0)
    answerMe(failing(503), signedIn(reader))

    renderProvider()
    await flushTimers(0)
    expect(auth?.authState.status).toBe('service_unavailable')
    expect(auth?.authState.retryCount).toBe(1)

    await act(async () => {
      await auth!.revalidateSession(15000)
    })
    expect(auth?.authState.status).toBe('authenticated')
    expect(auth?.authState.retryCount).toBe(0)

    await flushTimers(60000)
    expect(authMeCalls()).toHaveLength(2)
  }, 15000)

  it('still logs out on a definitive 401 whose refresh also fails', async () => {
    vi.useFakeTimers()
    answerMe(failing(401))

    renderProvider()
    await flushTimers(0)

    expect(auth?.authState.status).toBe('unauthenticated')
    expect(getAccessToken()).toBeNull()
    expect(authMeCalls()).toHaveLength(1)
  }, 15000)

  it('performs a single initial bootstrap probe under StrictMode', async () => {
    vi.useFakeTimers()

    renderStrictProvider()
    await flushTimers(0)
    await flushTimers(0)

    expect(auth?.authState.status).toBe('authenticated')
    expect(authMeCalls()).toHaveLength(1)
    expect(auth?.authState.retryCount).toBe(0)
  }, 15000)

  it('keeps the StrictMode persistent-outage budget bounded to one initial attempt plus five retries', async () => {
    vi.useFakeTimers()
    vi.spyOn(Math, 'random').mockReturnValue(0)
    answerMe(failing(503))

    renderStrictProvider()
    await flushTimers(0)
    expect(authMeCalls()).toHaveLength(1)

    // 1s + 2s + 4s + 8s + 16s of automatic retries.
    await flushTimers(31000)
    expect(authMeCalls()).toHaveLength(6)
    expect(auth?.authState.retryCount).toBe(5)
    expect(auth?.authState.status).toBe('service_unavailable')

    await flushTimers(60000)
    expect(authMeCalls()).toHaveLength(6)
  }, 15000)
})
