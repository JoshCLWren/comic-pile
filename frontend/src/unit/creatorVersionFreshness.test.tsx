import { QueryClientProvider } from '@tanstack/react-query'
import { act, renderHook, type PropsWithChildren } from '@testing-library/react'
import { AxiosError } from 'axios'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useCreatorDetail } from '../hooks/useCreatorDetail'
import {
  CREATOR_LIST_PAGE_SIZE,
  creatorListQueryOptions,
  useCreatorsList,
} from '../hooks/useCreatorsList'
import {
  CREATOR_VERSION_WRITE_DELAY_MS,
  startCreatorVersionFreshness,
} from '../query/creatorVersionFreshness'
import { createAppQueryClient } from '../query/queryClient'
import { clearSessionCache } from '../query/sessionCacheEffects'
import {
  READER_CACHE_MAX_AREA_CHARS,
  READER_CACHE_MAX_CHARS,
  READER_CACHE_MAX_ENTRIES,
  READER_CACHE_SAVE_DELAY_MS,
  startReaderCachePersistence,
  useReaderCacheOwner,
  type LibraryStamp,
} from '../query/readerCachePersistence'
import { READER_CACHE_STORAGE_KEY } from '../services/readerCacheStorage'
import type {
  CreatorDetailResponse,
  CreatorListItem,
  CreatorListResponse,
} from '../services/api-creators'
import api, { clearAccessToken, readStoredAccessToken, setAccessToken } from '../services/api'
import type { AuthState } from '../services/authState'

const NOW = new Date('2027-01-02T12:00:00Z')
const ADA = { id: 7, username: 'ada', is_admin: false }
const GRACE = { id: 8, username: 'grace', is_admin: false }

const SIGNED_IN: AuthState = {
  status: 'authenticated',
  isLoading: false,
  user: ADA,
  error: null,
  retryCount: 0,
  lastRetryAt: null,
}

const VERSION = 'GET /v2/libraryVersion'
const LIST = 'GET /v2/creators'
const DETAIL = 'GET /v2/creators/creator:1'

/** An unsigned token carrying only the claims the browser reads. */
function tokenFor(username: string): string {
  const bytes = new TextEncoder().encode(JSON.stringify({ sub: username }))
  return `header.${btoa(String.fromCharCode(...bytes))}.signature`
}

const COMPLETE_COVERAGE = {
  rated_issues_total: 4,
  rated_issues_with_creator_metadata: 4,
  ratings_complete: true,
  read_unrated_issues_total: 1,
  read_unrated_issues_with_creator_metadata: 1,
  read_unrated_complete: true,
  unread_issues_total: 2,
  unread_issues_with_creator_metadata: 2,
  upcoming_complete: true,
}

function makeItem(key: string, name: string): CreatorListItem {
  return {
    canonical_creator_key: key,
    display_name: name,
    normalized_roles: ['writer'],
    average_rating: 4,
    ratings_count: 1,
  }
}

function makePage(
  items: CreatorListItem[],
  overrides: Partial<CreatorListResponse> = {},
): CreatorListResponse {
  return {
    items,
    total: items.length,
    limit: CREATOR_LIST_PAGE_SIZE,
    offset: 0,
    coverage: COMPLETE_COVERAGE,
    ...overrides,
  }
}

function makeDetail(summaryName: string): CreatorDetailResponse {
  return {
    summary: {
      canonical_creator_key: 'creator:1',
      display_name: summaryName,
      normalized_roles: ['writer'],
      average_rating: 4.5,
      ratings_count: 2,
      read_unrated_count: 1,
      upcoming_count: 3,
    },
    coverage: COMPLETE_COVERAGE,
    role_stats: [],
    series_groups: [],
    series_groups_total: 0,
    series_groups_complete: true,
    rated_issues: [],
    rated_population_scope: 'headline_roles_only',
    headline_roles: ['writer'],
    read_unrated_issues: [],
    upcoming_issues: [],
    next_cursor: null,
    rating_distribution: null,
    insights: null,
  }
}

const server: {
  version: number
  as_of: string
  offline: boolean
  listPage: CreatorListResponse
  detail: CreatorDetailResponse
} = {
  version: 1,
  as_of: '2027-01-02',
  offline: false,
  listPage: makePage([makeItem('creator:1', 'Ada')]),
  detail: makeDetail('Test Creator'),
}

let requests: string[] = []
let client: ReturnType<typeof createAppQueryClient>
let stopFreshness = () => {}
let stopPersistence = () => {}
let unmount = () => {}
let view: {
  list: ReturnType<typeof useCreatorsList>
  detail: ReturnType<typeof useCreatorDetail>
} | null = null

const originalAdapter = api.defaults.adapter

function json(config: unknown, data: unknown) {
  return { status: 200, statusText: 'OK', headers: {}, config, data }
}

async function adapter(config: {
  method?: string
  url?: string
  params?: Record<string, unknown>
}) {
  const method = (config.method ?? 'get').toUpperCase()
  const path = (config.url ?? '').split('?')[0] ?? ''
  if (!path.includes('/auth/')) requests.push(`${method} ${path}`)
  if (path === '/v2/threads/' && method !== 'GET') {
    // The write endpoint moves the library version and the creator reads.
    server.version += 1
    server.as_of = '2027-01-03'
    server.listPage = makePage(
      [makeItem('creator:1', 'Ada'), makeItem('creator:new', 'New Creator')],
      { total: 3, next_cursor: 'page-2' },
    )
    server.detail = makeDetail('Renamed Creator')
    return json(config, {})
  }
  if (server.offline) throw new AxiosError('Network Error', 'ERR_NETWORK', config)
  if (path.endsWith('/libraryVersion')) {
    return json(config, { version: server.version, as_of: server.as_of })
  }
  if (path === '/v2/creators') {
    const cursor = config.params?.cursor
    if (cursor === 'page-2') {
      return json(config, makePage([makeItem('creator:3', 'Third')], { total: 3, offset: 2, next_cursor: null }))
    }
    return json(config, server.listPage)
  }
  if (path === '/v2/creators/creator:1') return json(config, server.detail)
  return json(config, [])
}

/** Lets pending requests answer without moving the clock past any delay. */
async function settle(ms = 0): Promise<void> {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms)
  })
}

async function waitFor(predicate: () => boolean, label: string): Promise<void> {
  for (let attempt = 0; attempt < 300; attempt += 1) {
    if (predicate()) return
    await settle(0)
  }
  throw new Error(`Timed out waiting for ${label}`)
}

const saved = () => settle(READER_CACHE_SAVE_DELAY_MS)

function creatorRequests(): string[] {
  return requests.filter((request) => request.startsWith('GET /v2/creators'))
}

function storedSnapshot(): { reader: { id: number }; library?: LibraryStamp; queries: Array<{ queryKey: string[]; state: { data?: unknown } }> } {
  const raw = localStorage.getItem(READER_CACHE_STORAGE_KEY)
  if (raw === null) throw new Error('no stored reader cache')
  return JSON.parse(raw)
}

function storedStamp(): LibraryStamp | null {
  return storedSnapshot().library ?? null
}

function listKey() {
  return creatorListQueryOptions({ search: '', sort: 'name', limit: CREATOR_LIST_PAGE_SIZE }).queryKey
}

function open() {
  client = createAppQueryClient()
  stopFreshness = startCreatorVersionFreshness(client)
  stopPersistence = startReaderCachePersistence(client, readStoredAccessToken)
  requests = []
  const wrapper = ({ children }: PropsWithChildren) => {
    useReaderCacheOwner(SIGNED_IN)
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
  const rendered = renderHook(() => {
    const list = useCreatorsList({ search: '', sort: 'name', limit: CREATOR_LIST_PAGE_SIZE })
    const detail = useCreatorDetail('creator:1')
    view = { list, detail }
    return null
  }, { wrapper })
  unmount = rendered.unmount
  return rendered
}

async function close() {
  await saved()
  unmount()
  stopFreshness()
  stopPersistence()
  client.clear()
}

beforeEach(() => {
  vi.useFakeTimers()
  vi.setSystemTime(NOW)
  localStorage.clear()
  Object.assign(server, {
    version: 1,
    as_of: '2027-01-02',
    offline: false,
    listPage: makePage([makeItem('creator:1', 'Ada')]),
    detail: makeDetail('Test Creator'),
  })
  setAccessToken(tokenFor(ADA.username))
  api.defaults.adapter = adapter
  vi.spyOn(console, 'error').mockImplementation(() => {})
})

afterEach(async () => {
  await settle(READER_CACHE_SAVE_DELAY_MS)
  unmount()
  stopFreshness()
  stopPersistence()
  client?.clear()
  api.defaults.adapter = originalAdapter
  clearAccessToken()
  localStorage.clear()
  vi.restoreAllMocks()
  vi.useRealTimers()
})

describe('creator reads on the device until the library version moves', () => {
  it('restores creator pages and makes no creator request when the version is unchanged', async () => {
    open()
    await waitFor(() => view!.list.items.length === 1 && view!.detail.summary !== null, 'initial creator data')
    await waitFor(() => storedStamp()?.version === server.version, 'stored version stamp')
    await saved()
    expect(creatorRequests().length).toBeGreaterThan(0)

    await close()

    requests = []
    open()
    await waitFor(() => view!.list.items.length === 1, 'restored creator list')
    await settle(2000)

    expect(creatorRequests()).toEqual([])
    expect(requests).toEqual([VERSION])
    expect(view!.list.items.map((item) => item.canonical_creator_key)).toEqual(['creator:1'])
    expect(view!.detail.summary?.display_name).toBe('Test Creator')
  })

  it('refetches creator pages when the library version moves', async () => {
    open()
    await waitFor(() => view!.list.items.length === 1 && view!.detail.summary !== null, 'initial creator data')
    await waitFor(() => storedStamp()?.version === server.version, 'stored version stamp')
    await saved()
    await close()

    server.version += 1
    server.as_of = '2027-01-03'
    server.listPage = makePage(
      [makeItem('creator:1', 'Ada'), makeItem('creator:new', 'New Creator')],
      { total: 3, next_cursor: 'page-2' },
    )
    server.detail = makeDetail('Renamed Creator')

    requests = []
    open()
    await waitFor(() => view!.list.items.some((item) => item.canonical_creator_key === 'creator:new'), 'refetched list')
    await waitFor(() => view!.detail.summary?.display_name === 'Renamed Creator', 'refetched detail')

    expect(creatorRequests().length).toBeGreaterThan(0)
    expect(storedStamp()?.version).toBe(server.version)
  })

  it('refetches and updates stored data after a local edit moves the version', async () => {
    open()
    await waitFor(() => view!.list.items.length === 1 && view!.detail.summary !== null, 'initial creator data')
    await waitFor(() => storedStamp()?.version === server.version, 'stored version stamp')
    await saved()

    requests = []
    await api.post('/v2/threads/', {})
    await settle(CREATOR_VERSION_WRITE_DELAY_MS + 500)
    await saved()

    expect(creatorRequests().length).toBeGreaterThan(0)
    expect(view!.list.items.map((item) => item.canonical_creator_key)).toEqual([
      'creator:1',
      'creator:new',
    ])
    expect(view!.detail.summary?.display_name).toBe('Renamed Creator')

    const snapshot = storedSnapshot()
    const storedList = snapshot.queries.find((query) => query.queryKey.length === 4 && query.queryKey[0] === 'creators' && query.queryKey[1] === 'list')
    expect(storedList).toBeDefined()
    const pages = (storedList!.state.data as { pages: CreatorListResponse[] }).pages
    expect(pages.some((page) => page.items.some((item) => item.canonical_creator_key === 'creator:new'))).toBe(true)
    const storedDetail = snapshot.queries.find((query) => query.queryKey[0] === 'creator' && query.queryKey[1] === 'detail')
    expect((storedDetail!.state.data as CreatorDetailResponse).summary.display_name).toBe('Renamed Creator')
    expect(storedStamp()?.version).toBe(server.version)
  })

  it('clears stored creator data on logout', async () => {
    open()
    await waitFor(() => view!.list.items.length === 1 && view!.detail.summary !== null, 'initial creator data')
    await waitFor(() => storedStamp()?.version === server.version, 'stored version stamp')
    await saved()

    clearSessionCache(client)
    await saved()

    expect(localStorage.getItem(READER_CACHE_STORAGE_KEY)).toBeNull()
    expect(client.getQueryData(listKey())).toBeUndefined()
    expect(client.getQueryData(['creator', 'detail', 'creator:1', { limit: 50 }])).toBeUndefined()
  })

  it('clears the previous reader on an account switch and serves the new reader', async () => {
    open()
    await waitFor(() => view!.list.items.length === 1 && view!.detail.summary !== null, 'initial creator data')
    await waitFor(() => storedStamp()?.version === server.version, 'stored version stamp')
    await saved()

    server.listPage = makePage([makeItem('creator:grace', 'Grace')])
    server.detail = makeDetail('Grace')
    setAccessToken(tokenFor(GRACE.username))
    clearSessionCache(client)
    await saved()

    expect(localStorage.getItem(READER_CACHE_STORAGE_KEY)).toBeNull()

    requests = []
    open()
    await waitFor(() => view!.list.items.length === 1 && view!.detail.summary !== null, 'new reader creator data')
    await saved()

    expect(view!.list.items.map((item) => item.canonical_creator_key)).toEqual(['creator:grace'])
    expect(view!.detail.summary?.display_name).toBe('Grace')
    const snapshot = storedSnapshot()
    expect(JSON.stringify(snapshot)).not.toContain('creator:1')
    expect(snapshot.reader.id).toBe(GRACE.id)
  })

  it('persists only the pages actually requested and serves them without a full hydration', async () => {
    server.listPage = makePage(
      [makeItem('creator:1', 'Ada'), makeItem('creator:2', 'Brynn')],
      { total: 3, next_cursor: 'page-2' },
    )
    open()
    await waitFor(() => view!.list.items.length === 2, 'first creator page')
    await act(async () => {
      await view!.loadMore()
    })
    await waitFor(() => view!.list.items.length === 3, 'second creator page')
    await saved()

    const snapshot = storedSnapshot()
    const storedList = snapshot.queries.find((query) => query.queryKey.length === 4 && query.queryKey[0] === 'creators' && query.queryKey[1] === 'list')
    const data = storedList!.state.data as { pages: CreatorListResponse[]; pageParams: unknown[] }
    expect(data.pages).toHaveLength(2)
    expect(data.pageParams).toHaveLength(2)

    await close()

    requests = []
    open()
    await waitFor(() => view!.list.items.length === 3, 'restored creator pages')
    await settle(2000)

    expect(creatorRequests()).toEqual([])
    expect(view!.list.items.map((item) => item.canonical_creator_key)).toEqual([
      'creator:1',
      'creator:2',
      'creator:3',
    ])
  })

  it('keeps stored creator data inside the area and total bounds', async () => {
    client = createAppQueryClient()
    stopPersistence = startReaderCachePersistence(client, readStoredAccessToken)
    const owner = renderHook(() => useReaderCacheOwner(SIGNED_IN))
    unmount = owner.unmount

    client.setQueryData(['creators', 'list', 'a'], { blob: 'x'.repeat(150_000) }, { updatedAt: NOW.getTime() })
    client.setQueryData(['creators', 'list', 'b'], { blob: 'x'.repeat(150_000) }, { updatedAt: NOW.getTime() - 1 })
    client.setQueryData(['creators', 'list', 'c'], { blob: 'x'.repeat(150_000) }, { updatedAt: NOW.getTime() - 2 })
    client.setQueryData(['other-a', 0], { blob: 'x'.repeat(190_000) }, { updatedAt: NOW.getTime() - 3 })
    client.setQueryData(['other-b', 0], { blob: 'x'.repeat(190_000) }, { updatedAt: NOW.getTime() - 4 })
    client.setQueryData(['other-c', 0], { blob: 'x'.repeat(190_000) }, { updatedAt: NOW.getTime() - 5 })
    client.setQueryData(['other-d', 0], { blob: 'x'.repeat(190_000) }, { updatedAt: NOW.getTime() - 6 })
    client.setQueryData(['other-e', 0], { blob: 'x'.repeat(190_000) }, { updatedAt: NOW.getTime() - 7 })
    client.setQueryData(['other-f', 0], { blob: 'x'.repeat(190_000) }, { updatedAt: NOW.getTime() - 8 })
    await saved()

    const snapshot = storedSnapshot()
    const creators = snapshot.queries.filter((query) => query.queryKey[0] === 'creators')
    const creatorsSize = creators.reduce((total, query) => total + JSON.stringify(query).length, 0)
    const totalSize = snapshot.queries.reduce((total, query) => total + JSON.stringify(query).length, 0)

    expect(creators.length).toBeLessThanOrEqual(2)
    expect(creatorsSize).toBeLessThanOrEqual(READER_CACHE_MAX_AREA_CHARS)
    expect(totalSize).toBeLessThanOrEqual(READER_CACHE_MAX_CHARS)
    expect(snapshot.queries.length).toBeLessThanOrEqual(READER_CACHE_MAX_ENTRIES)

    owner.unmount()
  })
})