import { type ReactNode } from 'react'
import { act, renderHook, waitFor } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { useSnoozedSeries } from '../pages/RollPage/useSnoozedSeries'
import { threadsApi } from '../services/api-threads'

let client: QueryClient
const batchGetSummaries = vi.spyOn(threadsApi, 'batchGetSummaries')

function wrapper({ children }: { children: ReactNode }) {
  return <QueryClientProvider client={client}>{children}</QueryClientProvider>
}

function renderSnoozedSeries(isRatingView = false) {
  return renderHook(
    () => useSnoozedSeries({ queryClient: client, isRatingView }),
    { wrapper },
  )
}

describe('useSnoozedSeries', () => {
  beforeEach(() => {
    client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    batchGetSummaries.mockReset()
    batchGetSummaries.mockResolvedValue({ threads: [] })
    globalThis.document.cookie = 'comicpile_roll_snoozes=; expires=Thu, 01 Jan 1970 00:00:00 GMT; path=/'
  })

  it('holds the count from the cookie before covers load', () => {
    globalThis.document.cookie = 'comicpile_roll_snoozes=[9,3,7]; path=/'
    const result = renderSnoozedSeries()
    expect(result.result.current.snoozedCount).toBe(3)
    expect(result.result.current.snoozedThreads).toEqual([])
    expect(result.result.current.snoozedCovers).toBeUndefined()
  })

  it('returns titles and covers for the snoozed ids', async () => {
    globalThis.document.cookie = 'comicpile_roll_snoozes=[9,3]; path=/'
    batchGetSummaries.mockResolvedValue({
      threads: [
        { id: 9, title: 'Saga', series_cover_image_url: 'https://example/saga.jpg' },
        { id: 3, title: 'Watchmen', series_cover_image_url: null },
      ],
    })
    const result = renderSnoozedSeries()
    await waitFor(() => expect(result.result.current.snoozedCovers).toBeDefined())
    expect(result.result.current.snoozedThreads).toEqual([
      { id: 3, title: 'Watchmen' },
      { id: 9, title: 'Saga' },
    ])
    expect(result.result.current.snoozedCovers).toEqual({
      3: null,
      9: 'https://example/saga.jpg',
    })
  })

  it('does not fetch while the rating view is open', () => {
    globalThis.document.cookie = 'comicpile_roll_snoozes=[9]; path=/'
    const result = renderSnoozedSeries(true)
    expect(result.result.current.snoozedCount).toBe(1)
    expect(result.result.current.snoozedThreads).toEqual([])
    expect(result.result.current.snoozedCovers).toBeUndefined()
    expect(batchGetSummaries).not.toHaveBeenCalled()
  })

  it('returns empty when no snoozes', () => {
    const result = renderSnoozedSeries()
    expect(result.result.current.snoozedCount).toBe(0)
    expect(result.result.current.snoozedThreads).toEqual([])
    expect(result.result.current.snoozedCovers).toBeUndefined()
    expect(batchGetSummaries).not.toHaveBeenCalled()
  })

  it('clears stale data when snoozes are removed', async () => {
    globalThis.document.cookie = 'comicpile_roll_snoozes=[9]; path=/'
    batchGetSummaries.mockResolvedValue({
      threads: [{ id: 9, title: 'Saga', series_cover_image_url: 'https://example/saga.jpg' }],
    })
    const result = renderSnoozedSeries()
    await waitFor(() => expect(result.result.current.snoozedThreads).toEqual([{ id: 9, title: 'Saga' }]))

    // Remove the snooze: the query key changes and the hook re-reads the cookie.
    globalThis.document.cookie = 'comicpile_roll_snoozes=; path=/'
    act(() => {
      result.rerender()
    })
    expect(result.result.current.snoozedCount).toBe(0)
    expect(result.result.current.snoozedThreads).toEqual([])
    expect(result.result.current.snoozedCovers).toBeUndefined()
  })
})
