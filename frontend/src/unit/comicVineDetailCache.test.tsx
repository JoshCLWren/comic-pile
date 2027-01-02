import { QueryClientProvider, type QueryClient } from '@tanstack/react-query'
import { renderHook, waitFor } from '@testing-library/react'
import type { ReactNode } from 'react'
import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest'
import { useComicVineIssueIntelligence } from '../hooks/useComicVineIssueIntelligence'
import {
  clearComicVineIssueIntelligence,
  invalidateComicVineDetails,
  invalidateComicVineImportStatus,
} from '../query/comicVineCacheEffects'
import { invalidateAfterCoverRefresh } from '../query/coverRefreshEffects'
import { invalidateAfterSeriesMappingCommit } from '../query/seriesMappingCacheEffects'
import { COMICVINE_DETAIL_MAX_AGE_MS } from '../query/comicVineDetailCache'
import { createAppQueryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import { startReaderCachePersistence } from '../query/readerCachePersistence'
import { comicVineApi } from '../services/api-comicvine'
import { READER_CACHE_STORAGE_KEY } from '../services/readerCacheStorage'

const DAY = 24 * 60 * 60 * 1000
const NOW = new Date('2027-01-02T12:00:00Z')
const ADA = { id: 7, username: 'ada', is_admin: false }
const DETAIL = {
  comicvine_issue_id: '4000-1',
  series_name: 'Saga',
  creators: [{ creator_id: 1, name: 'Fiona Staples', roles: ['artist'] }],
  metadata_status: 'complete',
}

function token(): string {
  const encode = (value: Record<string, string>) => btoa(JSON.stringify(value)).replace(/=+$/, '')
  return `${encode({ alg: 'none' })}.${encode({ sub: ADA.username })}.x`
}

/** Store one detail entry as a previous visit would have left it. */
function storeDetail(data: unknown, age: number, key: readonly unknown[] = queryKeys.comicVine.issueIntelligence(1)) {
  localStorage.setItem(READER_CACHE_STORAGE_KEY, JSON.stringify({
    version: 1,
    reader: ADA,
    queries: [{
      queryKey: key,
      queryHash: JSON.stringify(key),
      state: { data, dataUpdatedAt: NOW.getTime() - age, status: 'success' },
    }],
  }))
}

let client: QueryClient
let stop = () => {}
const read = vi.spyOn(comicVineApi, 'getIssueIntelligence')

function start() {
  stop = startReaderCachePersistence(client, token)
}

function openDetail() {
  return renderHook(() => useComicVineIssueIntelligence(1), {
    wrapper: ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={client}>{children}</QueryClientProvider>
    ),
  })
}

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date'] })
  vi.setSystemTime(NOW)
  localStorage.clear()
  client = createAppQueryClient()
  read.mockReset()
  // SAFETY: the cache rules read only metadata_status, and no test renders the other fields.
  read.mockResolvedValue(DETAIL as never)
})

afterEach(() => {
  stop()
  stop = () => {}
  client.clear()
  localStorage.clear()
  vi.useRealTimers()
})

describe('ComicVine detail kept on the device (#8412)', () => {
  test('a stored finished detail renders days later with no request', () => {
    storeDetail(DETAIL, 2 * DAY)
    start()

    const { result } = openDetail()

    expect(result.current.metadata).toEqual(DETAIL)
    expect(client.isFetching()).toBe(0)
    expect(read).not.toHaveBeenCalled()
  })

  test('a detail older than the window is dropped and read again', async () => {
    storeDetail(DETAIL, COMICVINE_DETAIL_MAX_AGE_MS + 1)
    start()

    openDetail()

    await waitFor(() => expect(read).toHaveBeenCalledTimes(1))
  })

  test.each([
    ['a missing mapping', null, queryKeys.comicVine.issueIntelligence(1)],
    ['incomplete metadata', { ...DETAIL, metadata_status: 'partial' }, queryKeys.comicVine.issueIntelligence(1)],
    ['related discovery', DETAIL, [...queryKeys.comicVine.issueIntelligence(1), 'related', null]],
    ['another ComicVine read', DETAIL, queryKeys.comicVine.issueIdentity(1)],
  ])('%s keeps the one day limit', (_label, data, key) => {
    storeDetail(data, DAY + 1, key)
    start()

    expect(client.getQueryData(key)).toBeUndefined()
  })

  test('a corrupt record is dropped and read again', async () => {
    localStorage.setItem(READER_CACHE_STORAGE_KEY, '{"version":1,"queries":"nope"')
    start()

    openDetail()

    expect(localStorage.getItem(READER_CACHE_STORAGE_KEY)).toBeNull()
    await waitFor(() => expect(read).toHaveBeenCalledTimes(1))
  })

  test.each([
    ['a removed mapping', (target: QueryClient) => clearComicVineIssueIntelligence(target, 1)],
    ['a series mapping commit', (target: QueryClient) => invalidateAfterSeriesMappingCommit(target, [1])],
    ['a series import', (target: QueryClient) => invalidateComicVineImportStatus(target, 5)],
    ['a cover and details refresh', (target: QueryClient) => invalidateAfterCoverRefresh(target)],
    ['a hydration or issue import', (target: QueryClient) => invalidateComicVineDetails(target)],
  ])('%s makes the next view read the server', async (_label, write) => {
    storeDetail(DETAIL, DAY)
    start()

    await write(client)
    openDetail()

    await waitFor(() => expect(read).toHaveBeenCalledTimes(1))
  })
})
