import { act, renderHook, waitFor } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { RELEASES_PAGE_SIZE, releasesQueryOptions, useReleases } from '../hooks/useReleases'
import { releasesApi, type Release } from '../services/api-releases'
import { queryKeys } from '../query/queryKeys'

const mockedList = vi.spyOn(releasesApi, 'list')

function release(overrides: Partial<Release> = {}): Release {
  // SAFETY: the release fixture supplies only the fields the hook returns
  return {
    id: 1,
    released_at: '2026-08-11T20:00:00Z',
    category: 'Queue',
    title: 'Queue cards open details',
    summary: 'Selecting a Queue card now opens its thread details reliably.',
    body: null,
    sort_order: 0,
    created_at: '2026-08-11T20:00:00Z',
    updated_at: '2026-08-11T20:00:00Z',
    ...overrides,
  } as Release
}

function pageOf(items: Release[], total: number, nextCursor: string | null = null) {
  return {
    releases: items,
    total,
    limit: RELEASES_PAGE_SIZE,
    next_cursor: nextCursor,
  }
}

function renderWithClient<T>(hook: () => T) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  const rendered = renderHook(hook, {
    wrapper: ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={client}>{children}</QueryClientProvider>
    ),
  })
  return { result: rendered.result, client, rerender: rendered.rerender }
}

beforeEach(() => {
  vi.clearAllMocks()
})

describe('releasesQueryOptions', () => {
  it('builds the canonical releases list key with the cursor in pageParam', () => {
    const options = releasesQueryOptions()

    expect(options.queryKey).toEqual(queryKeys.releases.list({ pageSize: RELEASES_PAGE_SIZE }))
    expect(options.initialPageParam).toBeNull()
  })

  it('continues from the server next_cursor', () => {
    const options = releasesQueryOptions()

    expect(
      options.getNextPageParam(pageOf([release({ id: 1 })], 2, 'cursor-1')),
    ).toBe('cursor-1')
  })

  it('stops paging when the server returns no next_cursor', () => {
    const options = releasesQueryOptions()

    expect(
      options.getNextPageParam(pageOf([release({ id: 1 })], 1)),
    ).toBeUndefined()
  })
})

describe('useReleases', () => {
  it('loads the first bounded page and reports no more pages without a next_cursor', async () => {
    mockedList.mockResolvedValue(pageOf([release({ id: 1 })], 1))

    const { result } = renderWithClient(() => useReleases())

    await waitFor(() => expect(result.current.releases).toHaveLength(1))
    expect(mockedList).toHaveBeenCalledWith(RELEASES_PAGE_SIZE, null)
    expect(result.current.total).toBe(1)
    expect(result.current.isPending).toBe(false)
    expect(result.current.isError).toBe(false)
    expect(result.current.hasMore).toBe(false)
  })

  it('appends older releases through loadMore using the server next_cursor', async () => {
    mockedList
      .mockResolvedValueOnce(pageOf([release({ id: 2, title: 'Newest release' })], 2, 'cursor-1'))
      .mockResolvedValueOnce(
        pageOf([release({ id: 1, title: 'Older release' })], 2),
      )

    const { result } = renderWithClient(() => useReleases())

    await waitFor(() => expect(result.current.releases).toHaveLength(1))
    expect(result.current.hasMore).toBe(true)

    await act(async () => {
      await result.current.loadMore()
    })

    await waitFor(() => expect(result.current.releases).toHaveLength(2))
    expect(mockedList).toHaveBeenNthCalledWith(1, RELEASES_PAGE_SIZE, null)
    expect(mockedList).toHaveBeenNthCalledWith(2, RELEASES_PAGE_SIZE, 'cursor-1')
    expect(result.current.hasMore).toBe(false)
  })

  it('retries the exact failed cursor without restarting loaded history', async () => {
    mockedList
      .mockResolvedValueOnce(pageOf([release({ id: 2, title: 'Newest release' })], 2, 'cursor-1'))
      .mockRejectedValueOnce(new Error('older page unavailable'))
      .mockResolvedValueOnce(
        pageOf([release({ id: 1, title: 'Recovered older release' })], 2),
      )

    const { result } = renderWithClient(() => useReleases())

    await waitFor(() => expect(result.current.releases).toHaveLength(1))
    await act(async () => {
      await result.current.loadMore()
    })
    await waitFor(() => expect(result.current.isError).toBe(true))
    expect(result.current.error?.message).toBe('older page unavailable')
    expect(result.current.releases).toHaveLength(1)

    await act(async () => {
      await result.current.retry()
    })

    await waitFor(() => expect(result.current.releases).toHaveLength(2))
    expect(mockedList).toHaveBeenNthCalledWith(2, RELEASES_PAGE_SIZE, 'cursor-1')
    expect(mockedList).toHaveBeenNthCalledWith(3, RELEASES_PAGE_SIZE, 'cursor-1')
  })

  it('retries the first page through retry when nothing has loaded', async () => {
    mockedList
      .mockRejectedValueOnce(new Error('release API unavailable'))
      .mockResolvedValueOnce(pageOf([], 0))

    const { result } = renderWithClient(() => useReleases())

    await waitFor(() => expect(result.current.isError).toBe(true))

    await act(async () => {
      await result.current.retry()
    })

    await waitFor(() => expect(mockedList).toHaveBeenCalledTimes(2))
    expect(mockedList).toHaveBeenNthCalledWith(2, RELEASES_PAGE_SIZE, null)
  })

  it('normalizes non-Error failures to the safe fallback message', async () => {
    mockedList.mockRejectedValue('offline')

    const { result } = renderWithClient(() => useReleases())

    await waitFor(() => expect(result.current.isError).toBe(true))
    expect(result.current.error?.message).toBe('Release notes could not be loaded.')
  })

  it('keeps the loadMore callback identity stable across re-renders', async () => {
    mockedList.mockResolvedValue(pageOf([release({ id: 1 })], 2, 'cursor-1'))

    const { result, rerender } = renderWithClient(() => useReleases())

    await waitFor(() => expect(result.current.releases).toHaveLength(1))
    const loadMore = result.current.loadMore

    rerender()

    // A stable identity lets the What's New auto-paging effect depend on
    // `loadMore` without re-running after every unrelated render.
    expect(result.current.loadMore).toBe(loadMore)
  })
})
