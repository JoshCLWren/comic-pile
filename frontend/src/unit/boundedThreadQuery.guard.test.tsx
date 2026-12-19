import { act, renderHook, waitFor } from '../test/renderWithQueryClient'
import type { PropsWithChildren } from 'react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { useQueueThreads } from '../hooks/useQueue'
import * as useThreadModule from '../hooks/useThread'
import api from '../services/api'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'

const THREADS = 'GET /api/v2/threads'
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger

const threadListReads = () => ledger.requests().filter(request => `${request.method} ${request.path}` === THREADS)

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
  ledger = installNetworkLedger(api, {
    handlers: {
      // The guard reads only ids and the page token, so each served row is just its id.
      [THREADS]: () => ({
        data: {
          threads: Array.from({ length: 51 }, (_, index) => ({ id: index + 1 })),
          next_page_token: 'page-2',
          active_count: 51,
        },
      }),
    },
  })
})

afterEach(() => {
  api.defaults.adapter = originalAdapter
})

describe('bounded thread hydration guard', () => {
  it('does not export the universal useThreads hook anymore', () => {
    expect('useThreads' in useThreadModule).toBe(false)
  })

  it('fetches a single bounded page and never auto-traverses pages', async () => {
    const wrapper = createWrapper()
    const { result } = renderHook(() => useQueueThreads(), { wrapper })

    await waitFor(() => expect(result.current.isPending).toBe(false))

    expect(threadListReads()).toHaveLength(1)
    expect(threadListReads()[0]!.query.page_size).toEqual(['50'])
    expect(threadListReads()[0]!.query.page_token).toBeUndefined()
    expect(result.current.data).toHaveLength(51)
    expect(result.current.nextPageToken).toBe('page-2')

    await act(async () => {
      await Promise.resolve()
    })

    expect(threadListReads()).toHaveLength(1)
  })
})
