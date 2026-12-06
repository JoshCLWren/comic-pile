import { renderHook, waitFor } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { comicVineApi } from '../services/api-comicvine'
import { useComicVineIssueIntelligence } from '../hooks/useComicVineIssueIntelligence'

vi.mock('../services/api-comicvine', async () => {
  const actual = await vi.importActual<typeof import('../services/api-comicvine')>('../services/api-comicvine')
  return { ...actual, comicVineApi: { getIssueIntelligence: vi.fn() } }
})

const getIntelligence = vi.mocked(comicVineApi.getIssueIntelligence)

/** A client whose explicit retry budget proves the related read overrides it. */
function makeWrapper() {
  const client = new QueryClient({
    defaultOptions: {
      queries: { retry: 3, retryDelay: 0 },
      mutations: { retry: false },
    },
  })
  return ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  )
}

describe('useComicVineIssueIntelligence related discovery (#6194)', () => {
  beforeEach(() => {
    getIntelligence.mockReset()
  })

  it('does not auto-retry the expensive related read; a truthful error and explicit Retry own recovery', async () => {
    getIntelligence.mockRejectedValue(new Error('timeout of 60000ms exceeded'))

    const { result } = renderHook(
      () => useComicVineIssueIntelligence(7, { enabled: true, includeRelated: true, identity: '7:100' }),
      { wrapper: makeWrapper() },
    )

    await waitFor(() => expect(result.current.isError).toBe(true))
    expect(getIntelligence).toHaveBeenCalledTimes(1)
    expect(getIntelligence).toHaveBeenCalledWith(7, true)
  })

  it('keeps the shared retry policy for the ordinary intelligence read', async () => {
    getIntelligence.mockRejectedValue(new Error('transient'))

    const { result } = renderHook(
      () => useComicVineIssueIntelligence(8),
      { wrapper: makeWrapper() },
    )

    await waitFor(() => expect(result.current.isError).toBe(true))
    expect(getIntelligence).toHaveBeenCalledTimes(4)
  })
})
