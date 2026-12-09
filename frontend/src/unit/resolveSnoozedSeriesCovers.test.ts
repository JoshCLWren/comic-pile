import { QueryClient } from '@tanstack/react-query'
import { describe, expect, it, vi } from 'vitest'
import { queryKeys } from '../query/queryKeys'
import { resolveSnoozedSeriesCovers } from '../pages/RollPage/resolveSnoozedSeriesCovers'
import type { ThreadListItem } from '../types'

function thread(id: number, cover: string | null): ThreadListItem {
  return {
    id,
    title: `Series ${id}`,
    issues_remaining: 1,
    total_issues: 5,
    next_unread_issue_number: '3',
    queue_position: id,
    status: 'active',
    is_blocked: false,
    blocking_reasons: [],
    notes: null,
    last_activity_at: null,
    created_at: '2026-11-19T00:00:00Z',
    comicvine_mapping: null,
    series_cover_image_url: cover,
  }
}

describe('resolveSnoozedSeriesCovers', () => {
  it('returns empty object for empty input', async () => {
    const client = new QueryClient()
    const api = { list: vi.fn() }
    const result = await resolveSnoozedSeriesCovers([], client, api)
    expect(result).toEqual({})
    expect(api.list).not.toHaveBeenCalled()
  })

  it('fetches from API when data is not in cache', async () => {
    const client = new QueryClient()
    const threads = [thread(1, 'https://example.com/cover.jpg')]
    const api = { list: vi.fn().mockResolvedValue({ threads, next_page_token: null }) }
    const result = await resolveSnoozedSeriesCovers([1], client, api)
    expect(result).toEqual({
      1: { title: 'Series 1', coverUrl: 'https://example.com/cover.jpg' },
    })
    expect(api.list).toHaveBeenCalledExactlyOnceWith({ page_size: 200 })
  })

  it('returns title and coverUrl for snoozed series from API', async () => {
    const client = new QueryClient()
    const threads = [thread(42, null)] // No cover
    const api = { list: vi.fn().mockResolvedValue({ threads, next_page_token: null }) }
    const result = await resolveSnoozedSeriesCovers([42], client, api)
    expect(result).toEqual({
      42: { title: 'Series 42', coverUrl: null },
    })
    expect(api.list).toHaveBeenCalledExactlyOnceWith({ page_size: 200 })
  })

  it('returns correct coverUrl for snoozed series with cover', async () => {
    const client = new QueryClient()
    const threads = [thread(7, 'https://example.test/plan.jpg')]
    const api = { list: vi.fn().mockResolvedValue({ threads, next_page_token: null }) }
    const result = await resolveSnoozedSeriesCovers([7], client, api)
    expect(result).toEqual({
      7: { title: 'Series 7', coverUrl: 'https://example.test/plan.jpg' },
    })
    expect(api.list).toHaveBeenCalledExactlyOnceWith({ page_size: 200 })
  })

  it('reuses the cached planner threads list without any HTTP request', async () => {
    const client = new QueryClient()
    client.setQueryData(queryKeys.thread.list(), [thread(7, 'https://example.test/plan.jpg')])
    const api = { list: vi.fn() }
    const result = await resolveSnoozedSeriesCovers([7], client, api)
    expect(result).toEqual({
      7: { title: 'Series 7', coverUrl: 'https://example.test/plan.jpg' },
    })
    expect(api.list).not.toHaveBeenCalled()
  })

  it('reuses cached Queue pages without a sequential HTTP waterfall', async () => {
    const client = new QueryClient()
    client.setQueryData(queryKeys.queue.list({ sort: 'position', pageSize: 100 }), {
      pages: [
        { threads: [thread(1, 'https://example.test/first.jpg')] },
        { threads: [thread(90, 'https://example.test/later.jpg')] },
      ],
      pageParams: [null, 'next'],
    })
    const api = { list: vi.fn() }
    const result = await resolveSnoozedSeriesCovers([90], client, api)
    expect(result).toEqual({
      90: { title: 'Series 90', coverUrl: 'https://example.test/later.jpg' },
    })
    expect(api.list).not.toHaveBeenCalled()
  })

  it('issues exactly one bounded first-page lookup only for unresolved ids', async () => {
    const client = new QueryClient()
    client.setQueryData(queryKeys.thread.list(), [thread(8, 'https://example.test/cached.jpg')])
    const api = {
      list: vi.fn().mockResolvedValue({
        threads: [thread(9, 'https://example.test/fresh.jpg')],
        next_page_token: null,
      }),
    }
    const result = await resolveSnoozedSeriesCovers([8, 9], client, api)
    expect(result).toEqual({
      8: { title: 'Series 8', coverUrl: 'https://example.test/cached.jpg' },
      9: { title: 'Series 9', coverUrl: 'https://example.test/fresh.jpg' },
    })
    expect(api.list).toHaveBeenCalledExactlyOnceWith({ page_size: 200 })
  })
})
