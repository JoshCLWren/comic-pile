import { describe, it, expect, vi } from 'vitest'
import { act, renderHook, waitFor } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { useInfiniteCollection, collectAllPages } from '../pagination'

const createWrapper = () => {
  const queryClient = new QueryClient({
    defaultOptions: {
      queries: { retry: false },
    },
  })
  return ({ children }: { children: React.ReactNode }) => (
    <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
  )
}

describe('collectAllPages', () => {
  it('collects all pages until exhausted', async () => {
    const pages = [
      { data: ['a', 'b'], next: 'token1' },
      { data: ['c', 'd'], next: 'token2' },
      { data: ['e'], next: null },
    ]
    let callCount = 0
    const fetchPage = vi.fn((_token: string | null) => {
      const page = pages[callCount++]
      return Promise.resolve(page)
    })

    const result = await collectAllPages({
      fetchPage,
      selectItems: (p: { data: string[]; next: string | null }) => p.data,
      selectNextToken: (p: { data: string[]; next: string | null }) => p.next,
    })

    expect(result.items).toEqual(['a', 'b', 'c', 'd', 'e'])
    expect(result.pages).toEqual(pages)
    expect(result.pageCount).toBe(3)
    expect(result.stopReason).toBe('exhausted')
    expect(fetchPage).toHaveBeenCalledTimes(3)
  })

  it('stops at maxPages', async () => {
    const pages = [
      { data: ['a'], next: '1' },
      { data: ['b'], next: '2' },
      { data: ['c'], next: '3' },
    ]
    let callCount = 0
    const fetchPage = vi.fn((_token: string | null) => {
      const page = pages[callCount++]
      return Promise.resolve(page)
    })

    const result = await collectAllPages({
      fetchPage,
      selectItems: (p: { data: string[]; next: string }) => p.data,
      selectNextToken: (p: { data: string[]; next: string }) => p.next,
      maxPages: 2,
    })

    expect(result.items).toEqual(['a', 'b'])
    expect(result.pageCount).toBe(2)
    expect(result.stopReason).toBe('max-pages')
  })

  it('detects repeated tokens', async () => {
    const pages = [
      { data: ['a'], next: 'token1' },
      { data: ['b'], next: 'token1' },
    ]
    let callCount = 0
    const fetchPage = vi.fn((_token: string | null) => {
      const page = pages[callCount++]
      return Promise.resolve(page)
    })

    const result = await collectAllPages({
      fetchPage,
      selectItems: (p: { data: string[]; next: string }) => p.data,
      selectNextToken: (p: { data: string[]; next: string }) => p.next,
    })

    expect(result.stopReason).toBe('repeat-token')
    expect(result.pageCount).toBe(2)
  })

  it.each([0, -1, 1.5, Number.NaN, Number.POSITIVE_INFINITY])(
    'throws on invalid maxPages %s',
    async (maxPages) => {
      await expect(collectAllPages({
        fetchPage: async () => ({}),
        selectItems: () => [],
        selectNextToken: () => null,
        maxPages,
      })).rejects.toThrow(RangeError)
    },
  )
})

describe('useInfiniteCollection', () => {
  it('initializes and fetches first page', async () => {
    const mockPage = { items: [1, 2], nextToken: 't1' }
    const queryFn = vi.fn().mockResolvedValue(mockPage)

    const { result } = renderHook(
      () => useInfiniteCollection({
        queryKey: ['test'],
        queryFn,
        initialPageParam: null,
        getNextPageParam: (p: { items: number[]; nextToken: string }) => p.nextToken,
        selectPage: (p: { items: number[]; nextToken: string }) => p.items,
      }),
      { wrapper: createWrapper() }
    )

    expect(result.current.isInitialLoading).toBe(true)

    await waitFor(() => expect(result.current.isInitialLoading).toBe(false))

    expect(result.current.items).toEqual([1, 2])
    expect(result.current.hasNextPage).toBe(true)
    expect(result.current.nextPageToken).toBe('t1')
  })

  it('deduplicates items using selectId', async () => {
    const pages = [
      { items: [{ id: 1, v: 'a' }, { id: 2, v: 'b' }], next: 't1' },
      { items: [{ id: 2, v: 'b' }, { id: 3, v: 'c' }], next: null },
    ]
    let callCount = 0
    const queryFn = vi.fn(() => Promise.resolve(pages[callCount++]))

    const { result } = renderHook(
      () => useInfiniteCollection({
        queryKey: ['test'],
        queryFn,
        initialPageParam: null,
        getNextPageParam: (p: { items: { id: number; v: string }[]; next: string | null }) => p.next,
        selectPage: (p: { items: { id: number; v: string }[]; next: string | null }) => p.items,
        selectId: (item: { id: number; v: string }) => item.id,
      }),
      { wrapper: createWrapper() }
    )

    await waitFor(() => expect(result.current.isInitialLoading).toBe(false))
    
    // Fetch next page
    await result.current.fetchNextPage()
    await waitFor(() => expect(result.current.isNextPageLoading).toBe(false))

    expect(result.current.items).toHaveLength(3)
    expect(result.current.items.map(i => i.id)).toEqual([1, 2, 3])
  })

  it('handles errors', async () => {
    const queryFn = vi.fn().mockRejectedValue(new Error('Fetch failed'))

    const { result } = renderHook(
      () => useInfiniteCollection({
        queryKey: ['test'],
        queryFn,
        initialPageParam: null,
        getNextPageParam: (_p: { items: never[] }) => null,
        selectPage: (_p: { items: never[] }) => [],
        retry: false,
      }),
      { wrapper: createWrapper() }
    )

    await waitFor(() => expect(result.current.isError).toBe(true))
    expect(result.current.error).toBeInstanceOf(Error)
  })

  it('honors the QueryClient retry policy when no retry option is supplied', async () => {
    const queryFn = vi.fn().mockRejectedValue(new Error('Fetch failed'))

    const { result } = renderHook(
      () => useInfiniteCollection({
        queryKey: ['default-retry-policy'],
        queryFn,
        initialPageParam: null,
        getNextPageParam: (_p: { items: never[] }) => null,
        selectPage: (_p: { items: never[] }) => [],
      }),
      { wrapper: createWrapper() }
    )

    await waitFor(() => expect(result.current.isError).toBe(true))
    // An omitted option must not re-enable retries through an explicit
    // `retry: undefined` override (the QueryClient above disables retries).
    expect(queryFn).toHaveBeenCalledTimes(1)
  })

  it('restarts the cursor chain when a filter query key changes', async () => {
    interface FilterPage {
      items: string[]
      nextToken: string | null
    }
    let search = 'first'
    const queryFn = vi.fn(async ({ pageParam }): Promise<FilterPage> => ({
      items: [`${search}-${pageParam ?? 'first'}`],
      nextToken: pageParam == null ? 't1' : null,
    }))
    const { result, rerender } = renderHook(
      () => useInfiniteCollection<string, FilterPage, string | null>({
        queryKey: ['filtered', search],
        queryFn,
        initialPageParam: null,
        getNextPageParam: (p) => p.nextToken,
        selectPage: (p) => p.items,
        retry: false,
      }),
      { wrapper: createWrapper() }
    )

    await waitFor(() => expect(result.current.items).toEqual(['first-first']))
    await result.current.fetchNextPage()
    await waitFor(() => expect(result.current.items).toEqual(['first-first', 'first-t1']))

    search = 'second'
    rerender()
    await waitFor(() => expect(result.current.items).toEqual(['second-first']))
    expect(queryFn).toHaveBeenLastCalledWith(expect.objectContaining({ pageParam: null }))
    expect(result.current.hasNextPage).toBe(true)
  })

  it('stops advancing when the server repeats a cursor', async () => {
    const queryFn = vi.fn()
      .mockResolvedValueOnce({ items: [1], nextToken: 'same' })
      .mockResolvedValueOnce({ items: [2], nextToken: 'same' })

    const { result } = renderHook(
      () => useInfiniteCollection({
        queryKey: ['repeated-cursor'],
        queryFn,
        initialPageParam: null,
        getNextPageParam: (p: { items: number[]; nextToken: string }) => p.nextToken,
        selectPage: (p: { items: number[]; nextToken: string }) => p.items,
        retry: false,
      }),
      { wrapper: createWrapper() }
    )

    await waitFor(() => expect(result.current.items).toEqual([1]))
    await result.current.fetchNextPage()
    await waitFor(() => expect(result.current.isNextPageLoading).toBe(false))

    // The repeated token is rejected by the shared paginator, so a third page
    // is never requested and the load-more affordance is retired.
    expect(result.current.items).toEqual([1, 2])
    expect(result.current.hasNextPage).toBe(false)
    expect(result.current.nextPageToken).toBeNull()
    expect(queryFn).toHaveBeenCalledTimes(2)
    await result.current.fetchNextPage()
    expect(queryFn).toHaveBeenCalledTimes(2)
  })

  it('handles disabled state', () => {
    const queryFn = vi.fn()
    const { result } = renderHook(
      () => useInfiniteCollection({
        queryKey: ['test'],
        queryFn,
        initialPageParam: null,
        getNextPageParam: (_p: { items: never[] }) => null,
        selectPage: (_p: { items: never[] }) => [],
        enabled: false,
      }),
      { wrapper: createWrapper() }
    )

    expect(result.current.isLoading).toBe(false)
    expect(queryFn).not.toHaveBeenCalled()
  })

  it('separates a failed next-page request from a failed first page', async () => {
    const queryFn = vi
      .fn()
      .mockResolvedValueOnce({ items: [1], nextToken: 't1' })
      .mockRejectedValueOnce(new Error('Fetch failed'))

    const { result } = renderHook(
      () => useInfiniteCollection({
        queryKey: ['next-page-error'],
        queryFn,
        initialPageParam: null,
        getNextPageParam: (p: { items: number[]; nextToken: string }) => p.nextToken,
        selectPage: (p: { items: number[]; nextToken: string }) => p.items,
        retry: false,
      }),
      { wrapper: createWrapper() }
    )

    await waitFor(() => expect(result.current.items).toEqual([1]))

    await result.current.fetchNextPage()
    await waitFor(() => expect(result.current.isError).toBe(true))

    // A next-page failure is resumable, so the paginator says so.
    expect(result.current.isFetchNextPageError).toBe(true)

    const failingFirstPage = vi.fn().mockRejectedValue(new Error('Fetch failed'))
    const { result: firstPage } = renderHook(
      () => useInfiniteCollection({
        queryKey: ['first-page-error'],
        queryFn: failingFirstPage,
        initialPageParam: null,
        getNextPageParam: (_p: { items: never[] }) => null,
        selectPage: (_p: { items: never[] }) => [],
        retry: false,
      }),
      { wrapper: createWrapper() }
    )

    await waitFor(() => expect(firstPage.current.isError).toBe(true))
    expect(firstPage.current.isFetchNextPageError).toBe(false)
  })

  it('restarts from the first page when a next-page cursor is stale', async () => {
    type CursorPage = { items: number[]; nextToken: string | null }
    const staleCursor = Object.assign(new Error('Request failed with status code 400'), {
      response: { status: 400 },
    })
    const queryFn = vi.fn<() => Promise<CursorPage>>()
      .mockResolvedValueOnce({ items: [1], nextToken: 't1' })
      .mockRejectedValueOnce(staleCursor)
      .mockResolvedValueOnce({ items: [2], nextToken: null })

    const { result } = renderHook(
      () => useInfiniteCollection({
        queryKey: ['stale-cursor'],
        queryFn,
        initialPageParam: null,
        getNextPageParam: (p: CursorPage) => p.nextToken,
        selectPage: (p: CursorPage) => p.items,
        isStalePageError: (error) => {
          // SAFETY: the test rejects with the object it shaped above, so the
          // optional response status is the only field read here.
          return (error as { response?: { status?: number } }).response?.status === 400
        },
        retry: false,
      }),
      { wrapper: createWrapper() }
    )

    await waitFor(() => expect(result.current.items).toEqual([1]))

    await act(async () => { await result.current.fetchNextPage() })

    // The dead cursor is not a reader error: the chain restarts at page one.
    await waitFor(() => expect(result.current.items).toEqual([2]))
    expect(result.current.isError).toBe(false)
    expect(queryFn).toHaveBeenLastCalledWith(expect.objectContaining({ pageParam: null }))
  })

  it('keeps a non-cursor next-page failure on the error surface', async () => {
    type CursorPage = { items: number[]; nextToken: string | null }
    const queryFn = vi.fn<() => Promise<CursorPage>>()
      .mockResolvedValueOnce({ items: [1], nextToken: 't1' })
      .mockRejectedValueOnce(new Error('Fetch failed'))

    const { result } = renderHook(
      () => useInfiniteCollection({
        queryKey: ['non-cursor-error'],
        queryFn,
        initialPageParam: null,
        getNextPageParam: (p: CursorPage) => p.nextToken,
        selectPage: (p: CursorPage) => p.items,
        isStalePageError: () => false,
        retry: false,
      }),
      { wrapper: createWrapper() }
    )

    await waitFor(() => expect(result.current.items).toEqual([1]))

    await act(async () => { await result.current.fetchNextPage() })

    await waitFor(() => expect(result.current.isError).toBe(true))
    expect(result.current.isFetchNextPageError).toBe(true)
  })

  it('forwards a background refresh interval to TanStack', async () => {
    vi.useFakeTimers()
    try {
      const queryFn = vi.fn().mockResolvedValue({ items: [1], nextToken: null })
      const { unmount } = renderHook(
        () => useInfiniteCollection({
          queryKey: ['refetch-interval'],
          queryFn,
          initialPageParam: null,
          getNextPageParam: () => null,
          selectPage: (p: { items: number[] }) => p.items,
          refetchInterval: 1000,
        }),
        { wrapper: createWrapper() },
      )

      // Flush the first fetch from pending promises, not from the timer queue.
      await act(async () => { await Promise.resolve() })
      await act(async () => { await Promise.resolve() })
      expect(queryFn).toHaveBeenCalledTimes(1)

      await act(async () => { await vi.advanceTimersByTimeAsync(1500) })
      expect(queryFn).toHaveBeenCalledTimes(2)
      unmount()
    } finally {
      vi.useRealTimers()
    }
  })

  it('does not poll when no refresh interval is supplied', async () => {
    vi.useFakeTimers()
    try {
      const queryFn = vi.fn().mockResolvedValue({ items: [1], nextToken: null })
      const { unmount } = renderHook(
        () => useInfiniteCollection({
          queryKey: ['no-refetch-interval'],
          queryFn,
          initialPageParam: null,
          getNextPageParam: () => null,
          selectPage: (p: { items: number[] }) => p.items,
        }),
        { wrapper: createWrapper() },
      )

      await act(async () => { await Promise.resolve() })
      await act(async () => { await Promise.resolve() })
      expect(queryFn).toHaveBeenCalledTimes(1)

      await act(async () => { await vi.advanceTimersByTimeAsync(5000) })
      expect(queryFn).toHaveBeenCalledTimes(1)
      unmount()
    } finally {
      vi.useRealTimers()
    }
  })
})
