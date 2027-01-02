import { QueryClient, QueryClientProvider, focusManager } from '@tanstack/react-query'
import { act, render } from '@testing-library/react'
import { AxiosError } from 'axios'
import { MemoryRouter, useNavigate } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest'
import { ReadingListIndexGallery } from '../components/readingLists/ReadingListIndexGallery'
import { useAmbientCovers } from '../hooks/useAmbientCovers'
import { useCompletedThreads } from '../hooks/useCompletedThreads'
import { useQueueThreads } from '../hooks/useQueue'
import {
  LIBRARY_VERSION_WRITE_DELAY_MS,
  startLibraryFreshness,
} from '../query/libraryVersionFreshness'
import { createAppQueryClient } from '../query/queryClient'
import {
  READER_CACHE_SAVE_DELAY_MS,
  startReaderCachePersistence,
  useReaderCacheOwner,
  type LibraryStamp,
} from '../query/readerCachePersistence'
import { clearSessionCache, invalidateAfterResumeRecovery } from '../query/sessionCacheEffects'
import api, { clearAccessToken, readStoredAccessToken, setAccessToken } from '../services/api'
import type { AuthState } from '../services/authState'
import { READER_CACHE_STORAGE_KEY } from '../services/readerCacheStorage'

const NOW = new Date('2027-01-02T12:00:00Z')
const ADA = { id: 7, username: 'ada', is_admin: false }
const SIGNED_IN: AuthState = {
  status: 'authenticated',
  isLoading: false,
  user: ADA,
  error: null,
  retryCount: 0,
  lastRetryAt: null,
}

const VERSION = 'GET /v2/libraryVersion'
/** The Queue and the Completed shelf are both read from the thread list. */
const THREADS = 'GET /v2/threads'
const LISTS = 'GET /v2/reading-lists'
const WALL = 'GET /v2/ambientCovers'

/** An unsigned token carrying only the claims the browser reads. */
function tokenFor(username: string): string {
  const bytes = new TextEncoder().encode(JSON.stringify({ sub: username }))
  return `header.${btoa(String.fromCharCode(...bytes))}.signature`
}

const originalAdapter = api.defaults.adapter
const server = { version: 1, as_of: '2027-01-02', offline: false, rejectWrites: false }
let requests: string[] = []

function body(path: string) {
  if (path.endsWith('/libraryVersion')) return { version: server.version, as_of: server.as_of }
  if (path.endsWith('/ambientCovers')) return { items: [], next_page_token: null }
  if (path.includes('/threads')) return { threads: [], next_page_token: null, active_count: 0 }
  return []
}

let stopFreshness = () => {}
let stopPersistence = () => {}
let client: QueryClient
let unmount = () => {}
let go: (path: string) => void = () => {}

function Screen() {
  useReaderCacheOwner(SIGNED_IN)
  useQueueThreads()
  useCompletedThreads()
  useAmbientCovers(4, { ownerId: ADA.id })
  go = useNavigate()
  return <ReadingListIndexGallery />
}

/** Lets pending requests answer without moving the clock past any delay. */
async function settle(ms = 10) {
  await vi.advanceTimersByTimeAsync(ms)
}

/** One app open: the same startup order as `main.tsx`. */
async function open() {
  client = createAppQueryClient()
  stopFreshness = startLibraryFreshness(client)
  stopPersistence = startReaderCachePersistence(client, readStoredAccessToken)
  requests = []
  ;({ unmount } = render(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={['/queue']}>
        <Screen />
      </MemoryRouter>
    </QueryClientProvider>,
  ))
  await settle()
}

async function close() {
  await settle(READER_CACHE_SAVE_DELAY_MS)
  unmount()
  stopFreshness()
  stopPersistence()
  client.clear()
}

function sent(): string[] {
  return [...requests].sort()
}

function storedStamp(): LibraryStamp | null {
  const raw = localStorage.getItem(READER_CACHE_STORAGE_KEY)
  if (raw === null) return null
  const snapshot: { library?: LibraryStamp } = JSON.parse(raw)
  return snapshot.library ?? null
}

async function write() {
  await settle(1000)
  requests = []
  const done = api.post('/v2/threads/', {}).catch(() => {})
  await settle(LIBRARY_VERSION_WRITE_DELAY_MS + 50)
  await done
}

beforeEach(() => {
  vi.useFakeTimers()
  vi.setSystemTime(NOW)
  localStorage.clear()
  Object.assign(server, { version: 1, as_of: '2027-01-02', offline: false, rejectWrites: false })
  setAccessToken(tokenFor(ADA.username))
  api.defaults.adapter = async (config) => {
    const method = (config.method ?? 'get').toUpperCase()
    const path = (config.url ?? '').split('?')[0] ?? ''
    if (!path.includes('/auth/')) requests.push(`${method} ${path}`)
    if (server.offline || (server.rejectWrites && method !== 'GET')) {
      throw new AxiosError('Network Error', 'ERR_NETWORK', config)
    }
    return { status: 200, statusText: 'OK', headers: {}, config, data: body(path) }
  }
  vi.spyOn(console, 'error').mockImplementation(() => {})
})

afterEach(async () => {
  await close()
  api.defaults.adapter = originalAdapter
  focusManager.setFocused(undefined)
  clearAccessToken()
  localStorage.clear()
  vi.restoreAllMocks()
  vi.useRealTimers()
})

describe('device data and the library version', () => {
  test('the first open loads each area once and stores the version', async () => {
    await open()
    await settle(READER_CACHE_SAVE_DELAY_MS)

    expect(sent()).toEqual([WALL, LISTS, VERSION, THREADS, THREADS].sort())
    expect(storedStamp()).toEqual({ version: 1, as_of: '2027-01-02' })
  })

  test('a repeat open with an unchanged version asks for the version only', async () => {
    await open()
    await close()
    await vi.advanceTimersByTimeAsync(10 * 60_000)

    await open()

    expect(sent()).toEqual([VERSION])
    expect(client.getQueryCache().getAll().filter((query) => query.state.data !== undefined).length)
      .toBeGreaterThanOrEqual(4)
  })

  test.each([
    ['version', { version: 2 }],
    ['release day', { as_of: '2027-01-03' }],
  ])('a changed %s reloads every area once', async (_label, change) => {
    await open()
    await close()
    await vi.advanceTimersByTimeAsync(60_000)
    Object.assign(server, change)

    await open()
    await settle(READER_CACHE_SAVE_DELAY_MS)

    expect(sent()).toEqual([WALL, LISTS, VERSION, THREADS, THREADS].sort())
    expect(storedStamp()).toEqual({ version: server.version, as_of: server.as_of })
  })

  test('returning to the app reloads only when the version moved', async () => {
    await open()
    await settle(60_000)
    requests = []

    focusManager.setFocused(false)
    focusManager.setFocused(true)
    await settle()
    expect(sent()).toEqual([VERSION])

    server.version = 2
    requests = []
    focusManager.setFocused(false)
    focusManager.setFocused(true)
    await settle()
    expect(sent()).toEqual([WALL, LISTS, VERSION, THREADS, THREADS].sort())
  })

  test('resume recovery leaves the areas to the version', async () => {
    await open()
    await settle(60_000)
    requests = []

    void invalidateAfterResumeRecovery(client)
    await settle()

    expect(sent().filter((request) => [THREADS, LISTS, WALL].includes(request))).toEqual([])
  })

  test('navigating back to the queue asks for the version, not the queue', async () => {
    await open()
    await settle(60_000)
    requests = []

    await act(async () => {
      go('/queue')
      await settle()
    })

    expect(sent()).toEqual([VERSION])
  })

  test('a local write reloads the lists, marks the wall stale and stores the new version', async () => {
    await open()
    server.version = 2

    await write()
    await settle(READER_CACHE_SAVE_DELAY_MS)

    expect(sent()).toEqual(['POST /v2/threads/', LISTS, VERSION, THREADS, THREADS].sort())
    expect(client.getQueryState(['covers', 'ambient', ADA.id])?.isInvalidated).toBe(true)
    expect(storedStamp()).toEqual({ version: 2, as_of: '2027-01-02' })
  })

  test('a failed write leaves the version and the data as they were', async () => {
    await open()
    server.rejectWrites = true

    await write()
    await settle(READER_CACHE_SAVE_DELAY_MS)

    expect(sent()).toEqual(['POST /v2/threads/', VERSION].sort())
    expect(storedStamp()).toEqual({ version: 1, as_of: '2027-01-02' })
  })

  test('an offline open shows the device data and keeps its version', async () => {
    await open()
    await close()
    await vi.advanceTimersByTimeAsync(60_000)
    server.offline = true

    await open()
    await settle(READER_CACHE_SAVE_DELAY_MS)

    expect(sent()).toEqual([VERSION])
    expect(storedStamp()).toEqual({ version: 1, as_of: '2027-01-02' })
  })

  test('signing out forgets the stored version with the data', async () => {
    await open()
    await settle(READER_CACHE_SAVE_DELAY_MS)

    unmount()
    clearSessionCache(client)

    expect(localStorage.getItem(READER_CACHE_STORAGE_KEY)).toBeNull()
  })
})
