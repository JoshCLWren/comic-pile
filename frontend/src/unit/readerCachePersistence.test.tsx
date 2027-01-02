import { MutationObserver, QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, renderHook, screen } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest'
import { AuthProvider, useAuth } from '../App'
import {
  READER_CACHE_MAX_AGE_MS,
  READER_CACHE_MAX_ENTRIES,
  READER_CACHE_MAX_ENTRY_CHARS,
  READER_CACHE_SAVE_DELAY_MS,
  initialAuthState,
  reconcileRestoredReader,
  startReaderCachePersistence,
  useReaderCacheOwner,
} from '../query/readerCachePersistence'
import { clearSessionCache } from '../query/sessionCacheEffects'
import api, { clearAccessToken, readStoredAccessToken, setAccessToken } from '../services/api'
import type { AuthState } from '../services/authState'
import { READER_CACHE_STORAGE_KEY } from '../services/readerCacheStorage'
import { installNetworkLedger } from '../test/network-budget/requestLedger'

const NOW = new Date('2027-01-02T12:00:00Z')
const ADA = { id: 7, username: 'ada', is_admin: false }

/** An unsigned token carrying only the claims the browser reads. */
function tokenFor(username: string): string {
  const bytes = new TextEncoder().encode(JSON.stringify({ sub: username }))
  return `header.${btoa(String.fromCharCode(...bytes))}.signature`
}

function snapshotFor(reader: typeof ADA, entries: Array<[string, unknown, number?]>): string {
  return JSON.stringify({
    version: 1,
    reader,
    queries: entries.map(([name, data, fetchedAt = NOW.getTime()]) => ({
      queryKey: [name],
      queryHash: JSON.stringify([name]),
      state: { data, dataUpdatedAt: fetchedAt, status: 'success', fetchStatus: 'idle' },
    })),
  })
}

function storedNames(): string[] {
  const raw = localStorage.getItem(READER_CACHE_STORAGE_KEY)
  if (raw === null) return []
  const snapshot: { queries: Array<{ queryKey: string[] }> } = JSON.parse(raw)
  return snapshot.queries.map((query) => query.queryKey[0]).sort()
}

let stop = () => {}
const originalAdapter = api.defaults.adapter
let client: QueryClient

function start() {
  stop = startReaderCachePersistence(client, readStoredAccessToken)
}

function signIn(username = ADA.username) {
  setAccessToken(tokenFor(username))
}

async function saved() {
  await vi.advanceTimersByTimeAsync(READER_CACHE_SAVE_DELAY_MS)
}

beforeEach(() => {
  vi.useFakeTimers()
  vi.setSystemTime(NOW)
  localStorage.clear()
  clearAccessToken()
  client = new QueryClient()
})

afterEach(() => {
  api.defaults.adapter = originalAdapter
  stop()
  client.clear()
  clearAccessToken()
  localStorage.clear()
  vi.useRealTimers()
})

describe('restoring the reader cache', () => {
  test('puts the stored data back, with its fetch time, before any request', () => {
    signIn()
    const fetchedAt = NOW.getTime() - 60_000
    localStorage.setItem(READER_CACHE_STORAGE_KEY, snapshotFor(ADA, [['queue', { titles: ['Saga'] }, fetchedAt]]))

    start()

    expect(client.getQueryData(['queue'])).toEqual({ titles: ['Saga'] })
    expect(client.getQueryState(['queue'])?.dataUpdatedAt).toBe(fetchedAt)
    expect(initialAuthState(false)).toMatchObject({ status: 'authenticated', isLoading: false, user: ADA })
    expect(initialAuthState(true)).toMatchObject({ status: 'checking', user: null })
  })

  test('drops entries older than the age limit', () => {
    signIn()
    localStorage.setItem(READER_CACHE_STORAGE_KEY, snapshotFor(ADA, [
      ['old', 1, NOW.getTime() - READER_CACHE_MAX_AGE_MS - 1],
      ['new', 2],
    ]))

    start()

    expect(client.getQueryData(['old'])).toBeUndefined()
    expect(client.getQueryData(['new'])).toBe(2)
  })

  test.each([
    ['not JSON', '{'],
    ['another schema', JSON.stringify({ version: 0, reader: ADA, queries: [] })],
    ['a bad entry', JSON.stringify({ version: 1, reader: ADA, queries: [{ queryKey: ['x'] }] })],
    ['oversized', snapshotFor(ADA, [['big', 'x'.repeat(2_000_000)]])],
    ['another reader', snapshotFor({ ...ADA, username: 'grace' }, [['queue', 1]])],
  ])('ignores and removes a record that is %s', (_label, raw) => {
    signIn()
    localStorage.setItem(READER_CACHE_STORAGE_KEY, raw)

    start()

    expect(client.getQueryCache().getAll()).toEqual([])
    expect(localStorage.getItem(READER_CACHE_STORAGE_KEY)).toBeNull()
    expect(initialAuthState(false).status).toBe('checking')
  })

  test('a reader id the server does not confirm empties the restored data', () => {
    signIn()
    localStorage.setItem(READER_CACHE_STORAGE_KEY, snapshotFor(ADA, [['queue', 1]]))
    start()

    reconcileRestoredReader(client, { id: 8, username: 'ada', is_admin: false })

    expect(client.getQueryData(['queue'])).toBeUndefined()
    expect(localStorage.getItem(READER_CACHE_STORAGE_KEY)).toBeNull()
  })

  test('the app shows the restored reader while the session check is still unanswered', () => {
    signIn('ada')
    localStorage.setItem(READER_CACHE_STORAGE_KEY, snapshotFor(ADA, []))
    start()
    // The session check never answers, as on a slow or unreachable network.
    installNetworkLedger(api, {
      handlers: { 'GET /api/v2/auth/me': () => new Promise<never>(() => {}) },
    })
    const Probe = () => <div data-testid="reader">{useAuth().user?.username ?? 'unknown'}</div>

    render(
      <QueryClientProvider client={client}>
        <MemoryRouter>
          <AuthProvider>
            <Probe />
          </AuthProvider>
        </MemoryRouter>
      </QueryClientProvider>,
    )

    expect(screen.getByTestId('reader')).toHaveTextContent('ada')
  })
})

describe('writing the reader cache', () => {
  /** A signed-in reader whose session the app has confirmed. */
  function startSignedIn() {
    signIn()
    start()
    const state: AuthState = {
      status: 'authenticated', isLoading: false, user: ADA, error: null, retryCount: 0, lastRetryAt: null,
    }
    renderHook(() => useReaderCacheOwner(state))
  }

  test('stores successful reads and restores them on the next start', async () => {
    startSignedIn()
    client.setQueryData(['queue'], { titles: ['Saga'] })
    await saved()
    stop()
    client = new QueryClient()

    start()

    expect(client.getQueryData(['queue'])).toEqual({ titles: ['Saga'] })
  })

  test('leaves out secrets, the demo, invalidated reads and values JSON would change', async () => {
    startSignedIn()
    client.setQueryData(['kept'], [1, 'two', null])
    client.setQueryData(['login'], { access_token: 'secret' })
    client.setQueryData(['nested'], { items: [{ password: 'secret' }] })
    client.setQueryData(['demo', 'roll'], 1)
    client.setQueryData(['map'], new Map([[1, 2]]))
    client.setQueryData(['date'], { at: new Date() })
    client.setQueryData(['stale'], 1)
    await client.invalidateQueries({ queryKey: ['stale'] })
    await saved()

    expect(storedNames()).toEqual(['kept'])
    expect(localStorage.getItem(READER_CACHE_STORAGE_KEY)).not.toContain('secret')
  })

  test('caps the entry count and entry size, keeping the newest', async () => {
    startSignedIn()
    for (let index = 0; index <= READER_CACHE_MAX_ENTRIES; index += 1) {
      client.setQueryData([`entry-${index}`], index, { updatedAt: NOW.getTime() - index })
    }
    client.setQueryData(['huge'], 'x'.repeat(READER_CACHE_MAX_ENTRY_CHARS))
    await saved()

    expect(storedNames()).toHaveLength(READER_CACHE_MAX_ENTRIES)
    expect(storedNames()).not.toContain('huge')
    expect(storedNames()).not.toContain(`entry-${READER_CACHE_MAX_ENTRIES}`)
  })

  test('stores no mutation and nothing while one is in flight', async () => {
    startSignedIn()
    client.setQueryData(['queue'], 1)
    await saved()
    let finish = () => {}
    const write = new MutationObserver(client, {
      mutationFn: (_variables: { password: string }) => new Promise<void>((resolve) => { finish = resolve }),
    })
    const pending = write.mutate({ password: 'secret' })
    client.setQueryData(['queue'], 'optimistic')
    await saved()

    expect(localStorage.getItem(READER_CACHE_STORAGE_KEY)).toBeNull()

    finish()
    await pending
    await saved()
    expect(storedNames()).toEqual(['queue'])
    expect(localStorage.getItem(READER_CACHE_STORAGE_KEY)).not.toContain('secret')
  })

  test('does not write under a reader the stored token no longer names', async () => {
    startSignedIn()
    await saved()
    localStorage.setItem('auth_token', tokenFor('grace'))
    const before = localStorage.getItem(READER_CACHE_STORAGE_KEY)

    client.setQueryData(['queue'], 'for the other tab')
    await saved()

    expect(localStorage.getItem(READER_CACHE_STORAGE_KEY)).toBe(before)
  })

  test('sign-out and account switch clear what is stored', async () => {
    startSignedIn()
    client.setQueryData(['queue'], 1)
    await saved()

    clearSessionCache(client)
    await saved()

    expect(localStorage.getItem(READER_CACHE_STORAGE_KEY)).toBeNull()
    expect(initialAuthState(false).status).toBe('checking')
  })

  test('dropping the stored token removes the stored cache at once', async () => {
    startSignedIn()
    client.setQueryData(['queue'], 1)
    await saved()

    clearAccessToken()

    expect(localStorage.getItem(READER_CACHE_STORAGE_KEY)).toBeNull()
  })
})
