import { renderHook, waitFor } from '../test/renderWithQueryClient'
import type { PropsWithChildren } from 'react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { useQueueThreads } from '../hooks/useQueue'
import { threadsApi as realThreadsApi } from '../services/api-threads'

const listThreads = vi.fn<typeof realThreadsApi.list>()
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
  listThreads.mockResolvedValue({ threads: [], next_page_token: null, active_count: 0 })
})

describe('useQueueThreads browse filter', () => {
  it('sends the issue-level maintenance filter and resets pages when it changes', async () => {
    const wrapper = createWrapper()
    const { rerender } = renderHook(
      ({ browse }: { browse: 'unmapped' | 'missing_cover' | 'upcoming' | 'blocked' | 'ready' }) =>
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

    rerender({ browse: 'upcoming' })
    await waitFor(() =>
      expect(listThreads).toHaveBeenCalledWith(
        expect.objectContaining({ browse: 'upcoming' }),
        undefined,
      ),
    )

    rerender({ browse: 'blocked' })
    await waitFor(() =>
      expect(listThreads).toHaveBeenCalledWith(
        expect.objectContaining({ browse: 'blocked' }),
        undefined,
      ),
    )

    rerender({ browse: 'ready' })
    await waitFor(() =>
      expect(listThreads).toHaveBeenCalledWith(
        expect.objectContaining({ browse: 'ready' }),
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

  it('sends selected tags with search, browse and sort, and resets pages when they change', async () => {
    const wrapper = createWrapper()
    const { rerender } = renderHook(
      ({ tagIds }: { tagIds: number[] }) =>
        useQueueThreads('hero', 'alphabetical', threadsApi, 'unmapped', tagIds),
      { wrapper, initialProps: { tagIds: [12, 11, 11] } },
    )

    await waitFor(() =>
      expect(listThreads).toHaveBeenCalledWith(
        expect.objectContaining({
          search: 'hero',
          sort: 'title',
          browse: 'unmapped',
          tags: '11,12',
          page_size: 50,
        }),
        undefined,
      ),
    )

    rerender({ tagIds: [11] })
    await waitFor(() =>
      expect(listThreads).toHaveBeenCalledWith(
        expect.objectContaining({ tags: '11' }),
        undefined,
      ),
    )

    rerender({ tagIds: [] })
    await waitFor(() =>
      expect(listThreads).toHaveBeenCalledWith(
        expect.not.objectContaining({ tags: expect.anything() }),
        undefined,
      ),
    )
  })
})
