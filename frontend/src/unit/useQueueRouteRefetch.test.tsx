import { act, renderHook, waitFor } from '../test/renderWithQueryClient'
import type { PropsWithChildren } from 'react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter, useNavigate } from 'react-router-dom'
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

describe('useQueueThreads route refetch', () => {
  it('refetches once when returning to the queue route with a new location key', async () => {
    const wrapper = createWrapper()
    const { result } = renderHook(
      () => {
        const navigate = useNavigate()
        const queue = useQueueThreads(undefined, 'position', threadsApi)
        return { navigate, queue }
      },
      { wrapper },
    )

    await waitFor(() => expect(listThreads).toHaveBeenCalledTimes(1))
    await waitFor(() => expect(result.current.queue.isPending).toBe(false))
    act(() => result.current.navigate('/queue'))
    act(() => result.current.navigate('/queue?page=2'))
    await waitFor(() => expect(listThreads).toHaveBeenCalledTimes(2))
  })
})
