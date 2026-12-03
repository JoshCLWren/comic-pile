import { act, renderHook, waitFor } from '@testing-library/react'
import type { PropsWithChildren } from 'react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  useActiveSeriesCount,
  useQueueThreads,
  useMoveToBack,
  useMoveToFront,
  useMoveToPosition,
  useShuffleQueue,
} from '../hooks/useQueue'
import type { QueueApi, QueueInvalidateFn } from '../hooks/useQueue'
import { threadsApi as realThreadsApi } from '../services/api-threads'
import { queryClient } from '../query/queryClient'
import type { QueueSortBy } from '../pages/QueuePage/useQueueFilters'

const moveToPosition = vi.fn()
const moveToFront = vi.fn()
const moveToBack = vi.fn()
const shuffle = vi.fn()
const invalidate = vi.fn<QueueInvalidateFn>()
const listThreads = vi.fn<typeof realThreadsApi.list>()

const queueApi: QueueApi = { moveToPosition, moveToFront, moveToBack, shuffle }
const threadsApi: Pick<typeof realThreadsApi, 'list'> = { list: listThreads }

function createWrapper() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  return function Wrapper({ children }: PropsWithChildren) {
    return (
      <QueryClientProvider client={client}>
        <MemoryRouter>{children}</MemoryRouter>
      </QueryClientProvider>
    )
  }
}

beforeEach(() => {
  vi.clearAllMocks()
  // SAFETY: the endpoint returns no body, so the mock resolves to undefined
  moveToPosition.mockResolvedValue(undefined as never)
  // SAFETY: the endpoint returns no body, so the mock resolves to undefined
  moveToFront.mockResolvedValue(undefined as never)
  // SAFETY: the endpoint returns no body, so the mock resolves to undefined
  moveToBack.mockResolvedValue(undefined as never)
  // SAFETY: the endpoint returns no body, so the mock resolves to undefined
  shuffle.mockResolvedValue(undefined as never)
  invalidate.mockResolvedValue()
  listThreads.mockResolvedValue({ threads: [], next_page_token: null, active_count: 0 })
})

describe('useQueueThreads (bounded incremental loader)', () => {
  it('fetches exactly one bounded page on mount', async () => {
    const wrapper = createWrapper()
    const { result } = renderHook(() => useQueueThreads(undefined, 'position', threadsApi), { wrapper })

    await waitFor(() => expect(result.current.isPending).toBe(false))

    expect(listThreads).toHaveBeenCalledTimes(1)
    expect(listThreads).toHaveBeenCalledWith(
      expect.objectContaining({ page_size: 50 }),
      undefined,
    )
    expect(result.current.data).toEqual([])
    expect(result.current.nextPageToken).toBeNull()
  })

  it('passes search and default sort on the initial page', async () => {
    listThreads.mockResolvedValue({
      // SAFETY: the stubbed page supplies only the fields the pager reads
      threads: [{ id: 1, title: 'Bat' } as never],
      next_page_token: null,
      active_count: 0,
    })

    const wrapper = createWrapper()
    const { result } = renderHook(() => useQueueThreads('bat', 'position', threadsApi), { wrapper })

    await waitFor(() => expect(result.current.isPending).toBe(false))

    expect(listThreads).toHaveBeenCalledWith(
      expect.objectContaining({ search: 'bat', sort: 'position', page_size: 50 }),
      undefined,
    )
    expect(result.current.data).toHaveLength(1)
  })

  it('sends the issue-level maintenance filter and resets pages when it changes', async () => {
    const wrapper = createWrapper()
    const { rerender } = renderHook(
      ({ browse }: { browse: 'unmapped' | 'missing_cover' }) =>
        useQueueThreads('', 'position', threadsApi, browse),
      { wrapper, initialProps: { browse: 'unmapped' } },
    )

    await waitFor(() =>
      expect(listThreads).toHaveBeenCalledWith(
        expect.objectContaining({ browse: 'unmapped', sort: 'position', page_size: 50 }),
        undefined,
      ),
    )

    // The filter is part of the query key, so switching it fetches a fresh
    // first page instead of appending onto the previous filter's cursor.
    rerender({ browse: 'missing_cover' })

    await waitFor(() =>
      expect(listThreads).toHaveBeenCalledWith(
        expect.objectContaining({ browse: 'missing_cover' }),
        undefined,
      ),
    )
  })

  it('omits the browse parameter for the unfiltered Queue', async () => {
    const wrapper = createWrapper()
    const { result } = renderHook(() => useQueueThreads(undefined, 'position', threadsApi), {
      wrapper,
    })

    await waitFor(() => expect(result.current.isPending).toBe(false))

    expect(listThreads).toHaveBeenCalledWith(
      expect.not.objectContaining({ browse: expect.anything() }),
      undefined,
    )
  })

  it('maps the alphabetical UI sort to the title API sort', async () => {
    listThreads.mockResolvedValue({ threads: [], next_page_token: null, active_count: 0 })

    const wrapper = createWrapper()
    // SAFETY: the sort literal is one of the values the sort type allows
    const { result } = renderHook(() => useQueueThreads('', 'alphabetical' as QueueSortBy, threadsApi), { wrapper })

    await waitFor(() => expect(result.current.isPending).toBe(false))

    expect(listThreads).toHaveBeenCalledWith(
      expect.objectContaining({ sort: 'title' }),
      undefined,
    )
  })

  it('does not include page_size when fetching a later cursor page', async () => {
    // SAFETY: the stubbed page supplies only the fields the pager reads
    listThreads
      .mockResolvedValueOnce({ threads: [{ id: 1 } as never], next_page_token: 'tok-2', active_count: 0 })
      .mockResolvedValueOnce({ threads: [{ id: 2 } as never], next_page_token: null, active_count: 0 })

    const wrapper = createWrapper()
    const { result } = renderHook(() => useQueueThreads(undefined, 'position', threadsApi), { wrapper })

    await waitFor(() => expect(result.current.isPending).toBe(false))

    await act(async () => {
      await result.current.loadMore()
    })

    expect(listThreads).toHaveBeenCalledTimes(2)
    expect(listThreads).toHaveBeenLastCalledWith(
      expect.not.objectContaining({ page_size: expect.anything() }),
      'tok-2',
    )
  })

  it('appends later pages without duplicating rows', async () => {
    // SAFETY: the stubbed page supplies only the fields the pager reads
    listThreads
      .mockResolvedValueOnce({ threads: [{ id: 1 } as never], next_page_token: 'tok-2', active_count: 0 })
      .mockResolvedValueOnce({ threads: [{ id: 2 } as never], next_page_token: null, active_count: 0 })

    const wrapper = createWrapper()
    const { result } = renderHook(() => useQueueThreads(undefined, 'position', threadsApi), { wrapper })

    await waitFor(() => expect(result.current.isPending).toBe(false))

    await act(async () => {
      await result.current.loadMore()
    })

    await waitFor(() => expect(result.current.data).toHaveLength(2))
    expect(listThreads).toHaveBeenCalledTimes(2)
    expect(result.current.nextPageToken).toBeNull()
  })

  it('drops a replayed thread id when a cursor page repeats a row', async () => {
    // A read-only revisit can refetch cached cursors after concurrent writes;
    // a repeated id must not become a second rendered series (#3604).
    // SAFETY: the stubbed pages supply only the fields the pager reads
    listThreads.mockResolvedValueOnce({
      threads: [{ id: 1 } as never, { id: 2 } as never],
      next_page_token: 'tok-2',
      active_count: 2,
    })
    // SAFETY: the stubbed pages supply only the fields the pager reads
    listThreads.mockResolvedValueOnce({
      threads: [{ id: 2 } as never, { id: 3 } as never],
      next_page_token: null,
      active_count: 3,
    })

    const wrapper = createWrapper()
    const { result } = renderHook(() => useQueueThreads(undefined, 'position', threadsApi), { wrapper })

    await waitFor(() => expect(result.current.isPending).toBe(false))

    await act(async () => {
      await result.current.loadMore()
    })

    await waitFor(() => expect(result.current.data).toHaveLength(3))
    expect(result.current.data?.map((thread) => thread.id)).toEqual([1, 2, 3])
  })

  it('loadMore is a no-op when there is no next page', async () => {
    // SAFETY: the stubbed page supplies only the fields the pager reads
    listThreads.mockResolvedValue({ threads: [{ id: 1 } as never], next_page_token: null, active_count: 0 })

    const wrapper = createWrapper()
    const { result } = renderHook(() => useQueueThreads(undefined, 'position', threadsApi), { wrapper })

    await waitFor(() => expect(result.current.isPending).toBe(false))

    await act(async () => {
      await result.current.loadMore()
    })

    expect(listThreads).toHaveBeenCalledTimes(1)
  })

  it('reports no next page token at the end of the list', async () => {
    // SAFETY: the stubbed page supplies only the fields the pager reads
    listThreads.mockResolvedValue({ threads: [{ id: 1 } as never], next_page_token: null, active_count: 0 })

    const wrapper = createWrapper()
    const { result } = renderHook(() => useQueueThreads(undefined, 'position', threadsApi), { wrapper })

    await waitFor(() => expect(result.current.isPending).toBe(false))

    expect(result.current.nextPageToken).toBeNull()
    expect(result.current.data).toHaveLength(1)
  })

  it('sets the error state when the initial request fails', async () => {
    listThreads.mockRejectedValueOnce(new Error('network'))

    const wrapper = createWrapper()
    const { result } = renderHook(() => useQueueThreads(undefined, 'position', threadsApi), { wrapper })

    await waitFor(() => expect(result.current.isError).toBe(true))
    expect(result.current.isPending).toBe(false)
  })

  it('surfaces an incremental-load error without discarding loaded pages', async () => {
    // SAFETY: the stubbed page supplies only the fields the pager reads
    listThreads
      .mockResolvedValueOnce({ threads: [{ id: 1 } as never], next_page_token: 'tok-2', active_count: 0 })
      .mockRejectedValueOnce(new Error('next page unavailable'))

    const wrapper = createWrapper()
    const { result } = renderHook(() => useQueueThreads(undefined, 'position', threadsApi), { wrapper })

    await waitFor(() => expect(result.current.isPending).toBe(false))

    await act(async () => {
      await result.current.loadMore()
    })

    await waitFor(() => expect(result.current.isError).toBe(true))
    expect(result.current.data).toHaveLength(1)
    expect(result.current.nextPageToken).toBe('tok-2')
  })

  it('keeps the previous rows visible while a search-key transition fetches', async () => {
    // SAFETY: the stubbed page supplies only the fields the pager reads
    listThreads
      .mockResolvedValueOnce({ threads: [{ id: 1, title: 'Saga' } as never], next_page_token: null, active_count: 0 })
      .mockImplementationOnce(() => new Promise(() => {})) // never resolves: search still in flight

    const wrapper = createWrapper()
    const { result, rerender } = renderHook(({ search }: { search: string }) => useQueueThreads(search, 'position', threadsApi), {
      wrapper,
      initialProps: { search: '' },
    })

    await waitFor(() => expect(result.current.isPending).toBe(false))
    expect(result.current.data).toHaveLength(1)

    rerender({ search: 'bat' })

    // While the new first page is still fetching, the previously rendered row
    // must NOT be cleared/blanked (keepPreviousData placeholder behavior).
    expect(result.current.data).toEqual([{ id: 1, title: 'Saga' }])
  })

  it('resets to the first compatible page when search changes', async () => {
    const wrapper = createWrapper()
    const { result, rerender } = renderHook(({ search }: { search: string }) => useQueueThreads(search, 'position', threadsApi), {
      wrapper,
      initialProps: { search: '' },
    })

    await waitFor(() => expect(result.current.isPending).toBe(false))
    expect(listThreads).toHaveBeenCalledTimes(1)

    listThreads.mockClear()
    rerender({ search: 'bat' })

    await waitFor(() =>
      expect(listThreads).toHaveBeenCalledWith(
        expect.objectContaining({ search: 'bat' }),
        undefined,
      ),
    )
    expect(listThreads).toHaveBeenCalledTimes(1)
  })

  it('keeps previous data visible while search query is fetching (#2343 focus retention)', async () => {
    listThreads.mockResolvedValueOnce({
      // SAFETY: the stubbed page supplies only the fields the pager reads
      threads: [{ id: 1, title: 'Batman' } as never],
      next_page_token: null,
      active_count: 0,
    })

    const wrapper = createWrapper()
    const { result, rerender } = renderHook(({ search }: { search: string }) => useQueueThreads(search, 'position', threadsApi), {
      wrapper,
      initialProps: { search: '' },
    })

    await waitFor(() => expect(result.current.isPending).toBe(false))
    expect(result.current.data).toHaveLength(1)
    expect(result.current.data).toContainEqual(expect.objectContaining({ id: 1, title: 'Batman' }))

    listThreads.mockClear()
listThreads.mockImplementation(
        () =>
          new Promise((resolve) => {
            setTimeout(
              // SAFETY: the stubbed page supplies only the fields the pager reads
              () => resolve({ threads: [{ id: 2, title: 'Batgirl' } as never], next_page_token: null, active_count: 0 }),
              100,
            )
          }),
      )

    rerender({ search: 'bat' })

    // With keepPreviousData, placeholder data keeps the query in a "has data"
    // state, so isPending stays false. The critical fix is that data is NOT
    // null during the fetch, which prevents the full-screen loader from
    // unmounting the search input and dropping focus.
    await waitFor(() => {
      expect(listThreads).toHaveBeenCalled()
      expect(result.current.data).not.toBeNull()
      expect(result.current.data).toContainEqual(expect.objectContaining({ id: 1, title: 'Batman' }))
    })

    await waitFor(() => expect(result.current.data).toContainEqual(expect.objectContaining({ id: 2, title: 'Batgirl' })))
  })

  it('resets and re-requests the first page when sort changes', async () => {
    const wrapper = createWrapper()
    const { result, rerender } = renderHook(
      ({ sort }: { sort: QueueSortBy }) => useQueueThreads('', sort, threadsApi),
      { wrapper, initialProps: { sort: 'position' } },
    )

    await waitFor(() => expect(result.current.isPending).toBe(false))
    listThreads.mockClear()

    // SAFETY: the sort literal is one of the values the sort type allows
    rerender({ sort: 'created' as QueueSortBy })

    await waitFor(() =>
      expect(listThreads).toHaveBeenCalledWith(
        expect.objectContaining({ sort: 'created' }),
        undefined,
      ),
    )
    expect(listThreads).toHaveBeenCalledTimes(1)
  })

  it.each([
    { name: 'unfiltered M of M', search: undefined, active: 5, filtered: 5, expected: '5 of 5 series' },
    { name: 'filtered N of M', search: 'alpha', active: 5, filtered: 2, expected: '2 of 5 series' },
    { name: 'zero matches', search: 'zzz', active: 5, filtered: 0, expected: '0 of 5 series' },
    { name: 'empty queue', search: undefined, active: 0, filtered: 0, expected: '0 of 0 series' },
  ])('derives $name from the settled first page (#3614)', async ({ search, active, filtered, expected }) => {
    listThreads.mockResolvedValue({
      threads: [],
      next_page_token: null,
      active_count: active,
      filtered_count: filtered,
    })

    const wrapper = createWrapper()
    const { result } = renderHook(() => useQueueThreads(search, 'position', threadsApi), { wrapper })

    await waitFor(() => expect(result.current.isPending).toBe(false))
    expect(result.current.activeCount).toBe(active)
    expect(result.current.filteredCount).toBe(filtered)
    expect(result.current.isPlaceholderData).toBe(false)
    expect(result.current.resultCountText).toBe(expected)
  })

  it('marks a search-key transition as placeholder instead of showing old counts', async () => {
    // SAFETY: the paginator reads only id and title from this partial row fixture.
    listThreads
      .mockResolvedValueOnce({
        threads: [{ id: 1, title: 'Saga' } as never],
        next_page_token: null,
        active_count: 5,
        filtered_count: 5,
      })
      .mockImplementationOnce(() => new Promise(() => {}))

    const wrapper = createWrapper()
    const { result, rerender } = renderHook(
      ({ search }: { search: string }) => useQueueThreads(search, 'position', threadsApi),
      { wrapper, initialProps: { search: '' } },
    )

    await waitFor(() => expect(result.current.resultCountText).toBe('5 of 5 series'))
    rerender({ search: 'bat' })

    expect(result.current.isPlaceholderData).toBe(true)
    expect(result.current.data).toEqual([{ id: 1, title: 'Saga' }])
    expect(result.current.resultCountText).toBe('Updating series count…')
  })

  it('marks a sort-key transition as placeholder instead of showing old counts', async () => {
    // SAFETY: the paginator reads only id and title from this partial row fixture.
    listThreads
      .mockResolvedValueOnce({
        threads: [{ id: 1, title: 'Saga' } as never],
        next_page_token: null,
        active_count: 5,
        filtered_count: 5,
      })
      .mockImplementationOnce(() => new Promise(() => {}))

    const wrapper = createWrapper()
    const { result, rerender } = renderHook(
      ({ sort }: { sort: QueueSortBy }) => useQueueThreads('', sort, threadsApi),
      { wrapper, initialProps: { sort: 'position' } },
    )

    await waitFor(() => expect(result.current.resultCountText).toBe('5 of 5 series'))
    rerender({ sort: 'alphabetical' })

    expect(result.current.isPlaceholderData).toBe(true)
    expect(result.current.resultCountText).toBe('Updating series count…')
  })

  it('keeps the newest search count when an older request settles late', async () => {
    let resolveAlpha: (page: Awaited<ReturnType<typeof realThreadsApi.list>>) => void = () => undefined
    listThreads
      .mockResolvedValueOnce({ threads: [], next_page_token: null, active_count: 5, filtered_count: 5 })
      .mockImplementationOnce(
        () => new Promise((resolve) => { resolveAlpha = resolve }),
      )
      .mockResolvedValueOnce({
        // SAFETY: the paginator reads only id and title from this partial row fixture.
        threads: [{ id: 2, title: 'Beta' } as never],
        next_page_token: null,
        active_count: 5,
        filtered_count: 1,
      })

    const wrapper = createWrapper()
    const { result, rerender } = renderHook(
      ({ search }: { search: string }) => useQueueThreads(search, 'position', threadsApi),
      { wrapper, initialProps: { search: '' } },
    )

    await waitFor(() => expect(result.current.resultCountText).toBe('5 of 5 series'))
    rerender({ search: 'alpha' })
    await waitFor(() => expect(result.current.resultCountText).toBe('Updating series count…'))
    rerender({ search: 'beta' })
    await waitFor(() => expect(result.current.resultCountText).toBe('1 of 5 series'))

    resolveAlpha({
      // SAFETY: the paginator reads only id and title from these partial row fixtures.
      threads: [{ id: 1, title: 'Alpha One' } as never, { id: 3, title: 'Alpha Two' } as never],
      next_page_token: null,
      active_count: 5,
      filtered_count: 2,
    })
    await act(async () => {})
    expect(result.current.resultCountText).toBe('1 of 5 series')
  })

  it('uses the newest whole-queue totals returned by a cursor page', async () => {
    // SAFETY: this pagination regression needs only stable row ids.
    listThreads
      .mockResolvedValueOnce({
        threads: [{ id: 1 } as never],
        next_page_token: 'tok-2',
        active_count: 5,
        filtered_count: 2,
      })
      .mockResolvedValueOnce({
        threads: [{ id: 2 } as never],
        next_page_token: null,
        active_count: 6,
        filtered_count: 3,
      })

    const wrapper = createWrapper()
    const { result } = renderHook(() => useQueueThreads('alpha', 'position', threadsApi), { wrapper })

    await waitFor(() => expect(result.current.resultCountText).toBe('2 of 5 series'))
    await act(async () => { await result.current.loadMore() })

    await waitFor(() => expect(result.current.data).toHaveLength(2))
    expect(result.current.activeCount).toBe(6)
    expect(result.current.filteredCount).toBe(3)
    expect(result.current.resultCountText).toBe('3 of 6 series')
  })

  it('hides old counts during a same-key refresh and adopts its changed totals', async () => {
    let resolveRefresh: (page: Awaited<ReturnType<typeof realThreadsApi.list>>) => void = () => undefined
    listThreads
      .mockResolvedValueOnce({
        threads: [],
        next_page_token: null,
        active_count: 5,
        filtered_count: 1,
      })
      .mockImplementationOnce(
        () => new Promise((resolve) => { resolveRefresh = resolve }),
      )

    const wrapper = createWrapper()
    const { result } = renderHook(() => useQueueThreads('alpha', 'position', threadsApi), { wrapper })
    await waitFor(() => expect(result.current.resultCountText).toBe('1 of 5 series'))

    let refresh: Promise<void> = Promise.resolve()
    act(() => {
      refresh = result.current.refetch()
    })
    await waitFor(() => expect(result.current.resultCountText).toBe('Updating series count…'))

    resolveRefresh({
      threads: [],
      next_page_token: null,
      active_count: 5,
      filtered_count: 0,
    })
    await act(async () => { await refresh })
    await waitFor(() => expect(result.current.resultCountText).toBe('0 of 5 series'))
  })

  it('does not invent a count when the settled response omits filtered_count', async () => {
    listThreads.mockResolvedValue({ threads: [], next_page_token: null, active_count: 5 })

    const wrapper = createWrapper()
    const { result } = renderHook(() => useQueueThreads(undefined, 'position', threadsApi), { wrapper })

    await waitFor(() => expect(result.current.isPending).toBe(false))
    expect(result.current.resultCountText).toBe('Series count unavailable.')
  })

  it('shows an unavailable count when the first page fails', async () => {
    listThreads.mockRejectedValue(new Error('Network error'))

    const wrapper = createWrapper()
    const { result } = renderHook(() => useQueueThreads(undefined, 'position', threadsApi), { wrapper })

    await waitFor(() => expect(result.current.isError).toBe(true))
    expect(result.current.resultCountText).toBe('Series count unavailable.')
  })

  it('does not retain an old count when a new search fails', async () => {
    listThreads
      .mockResolvedValueOnce({ threads: [], next_page_token: null, active_count: 5, filtered_count: 5 })
      .mockRejectedValueOnce(new Error('Search unavailable'))

    const wrapper = createWrapper()
    const { result, rerender } = renderHook(
      ({ search }: { search: string }) => useQueueThreads(search, 'position', threadsApi),
      { wrapper, initialProps: { search: '' } },
    )

    await waitFor(() => expect(result.current.resultCountText).toBe('5 of 5 series'))
    rerender({ search: 'alpha' })

    await waitFor(() => expect(result.current.isError).toBe(true))
    expect(result.current.resultCountText).toBe('Series count unavailable.')
  })

  it('keeps settled first-page counts when only a next-page fetch fails', async () => {
    // SAFETY: this pagination regression needs only a stable row id.
    listThreads
      .mockResolvedValueOnce({
        threads: [{ id: 1 } as never],
        next_page_token: 'tok-2',
        active_count: 5,
        filtered_count: 5,
      })
      .mockRejectedValueOnce(new Error('page_token error'))

    const wrapper = createWrapper()
    const { result } = renderHook(() => useQueueThreads(undefined, 'position', threadsApi), { wrapper })

    await waitFor(() => expect(result.current.isPending).toBe(false))
    await act(async () => { await result.current.loadMore() })

    await waitFor(() => expect(result.current.isError).toBe(true))
    expect(result.current.resultCountText).toBe('5 of 5 series')
  })
})

it('moves queue position and reconciles only queue-owned read models', async () => {
  const wrapper = createWrapper()
  const { result } = renderHook(() => useMoveToPosition({ api: queueApi, invalidate }), { wrapper })

  await act(async () => {
    await result.current.mutate({ id: 4, position: 2 })
  })

  expect(moveToPosition).toHaveBeenCalledWith(4, 2)
  expect(invalidate).toHaveBeenCalledWith(queryClient)
})

it('moves thread to front and back and reconciles after each mutation', async () => {
  const wrapper = createWrapper()
  const { result: frontResult } = renderHook(() => useMoveToFront({ api: queueApi, invalidate }), { wrapper })
  await act(async () => {
    await frontResult.current.mutate(8)
  })

  const { result: backResult } = renderHook(() => useMoveToBack({ api: queueApi, invalidate }), { wrapper })
  await act(async () => {
    await backResult.current.mutate(9)
  })

  expect(moveToFront).toHaveBeenCalledWith(8)
  expect(moveToBack).toHaveBeenCalledWith(9)
  expect(invalidate).toHaveBeenCalledTimes(2)
  expect(invalidate).toHaveBeenNthCalledWith(1, queryClient)
  expect(invalidate).toHaveBeenNthCalledWith(2, queryClient)
})

it('shuffles the queue and reconciles queue-owned read models', async () => {
  const wrapper = createWrapper()
  const { result } = renderHook(() => useShuffleQueue({ api: queueApi, invalidate }), { wrapper })

  await act(async () => {
    await result.current.mutate()
  })

  expect(shuffle).toHaveBeenCalled()
  expect(invalidate).toHaveBeenCalledWith(queryClient)
})

it('does not invalidate cache when a queue mutation fails', async () => {
  moveToFront.mockRejectedValueOnce(new Error('move failed'))
  const wrapper = createWrapper()
  const { result } = renderHook(() => useMoveToFront({ api: queueApi, invalidate }), { wrapper })

  await expect(
    act(async () => {
      await result.current.mutate(8)
    }),
  ).rejects.toThrow('move failed')

  expect(invalidate).not.toHaveBeenCalled()
})

describe('useActiveSeriesCount (bounded whole-queue total)', () => {
  it('issues no request until the confirmation needs the total (#3261)', async () => {
    const wrapper = createWrapper()
    const { result, rerender } = renderHook(({ enabled }: { enabled: boolean }) => useActiveSeriesCount(enabled, threadsApi), {
      wrapper,
      initialProps: { enabled: false },
    })

    expect(result.current).toBeNull()
    expect(listThreads).not.toHaveBeenCalled()

    rerender({ enabled: true })

    await waitFor(() => expect(result.current).toBe(0))
    // One bounded row request, never a hydrated queue page.
    expect(listThreads).toHaveBeenCalledTimes(1)
    expect(listThreads).toHaveBeenCalledWith({ page_size: 1 })
  })

  it('reports null when the bounded total cannot be read', async () => {
    listThreads.mockRejectedValueOnce(new Error('count unavailable'))
    const wrapper = createWrapper()
    const { result } = renderHook(() => useActiveSeriesCount(true, threadsApi), { wrapper })

    await waitFor(() => expect(result.current).toBeNull())
    expect(listThreads).toHaveBeenCalledTimes(1)
  })
})
