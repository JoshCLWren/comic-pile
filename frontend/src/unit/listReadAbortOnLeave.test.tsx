/**
 * Issue #7621: a list read must stop when the reader leaves the page. The
 * query function hands the TanStack Query abort signal to the HTTP client, so
 * the browser drops the request and the server cancels its database query.
 */
import { renderHook } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { describe, expect, it, vi } from 'vitest'
import { useCreatorShowcase, type CreatorShowcaseApi } from '../hooks/useCreatorShowcase'
import { createCreatorsApi, type CreatorShowcaseResponse } from '../services/api-creators'
import { createThreadsApi } from '../services/api-threads'
import { createHttpClientStub } from './httpClientStub'

function wrapperFor(client: QueryClient) {
  return function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
}

describe('list reads carry the abort signal to the HTTP client (#7621)', () => {
  it('threadsApi.list passes the signal in the request config', async () => {
    const client = createHttpClientStub()
    const signal = new AbortController().signal
    await createThreadsApi(client).list({ search: 'saga' }, null, { signal })

    expect(client.get).toHaveBeenCalledWith('/v2/threads', {
      params: { search: 'saga' },
      signal,
    })
  })

  it('threadsApi.listCompleted passes the signal in the request config', async () => {
    const client = createHttpClientStub()
    const signal = new AbortController().signal
    await createThreadsApi(client).listCompleted('saga', 'title', null, 10, { signal })

    expect(client.get).toHaveBeenCalledWith('/v2/threads', {
      params: { collection: 'completed', search: 'saga', sort: 'title', page_size: 10 },
      signal,
    })
  })

  it('creatorsApi.getShowcase passes the signal in the request config', async () => {
    const client = createHttpClientStub()
    const signal = new AbortController().signal
    await createCreatorsApi(client).getShowcase({}, { signal })

    expect(client.get).toHaveBeenCalledWith(
      '/v2/creators/showcase',
      expect.objectContaining({ signal }),
    )
  })
})

describe('leaving the page aborts the in-flight showcase read (#7621)', () => {
  it('aborts the request signal when the last reader unmounts', async () => {
    const seen: AbortSignal[] = []
    const getShowcase = vi.fn(
      (_params?: unknown, options?: { signal?: AbortSignal }) =>
        new Promise<CreatorShowcaseResponse>(() => {
          if (options?.signal) seen.push(options.signal)
        }),
    )
    const api = { getShowcase } satisfies CreatorShowcaseApi
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })

    const { unmount } = renderHook(() => useCreatorShowcase(api), {
      wrapper: wrapperFor(client),
    })
    await vi.waitFor(() => expect(seen).toHaveLength(1))
    expect(seen[0]?.aborted).toBe(false)

    unmount()

    await vi.waitFor(() => expect(seen[0]?.aborted).toBe(true))
    client.clear()
  })
})
