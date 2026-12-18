import { QueryClient } from '@tanstack/react-query'
import { describe, expect, it, vi } from 'vitest'
import { resolveSnoozedSeriesCovers } from '../pages/RollPage/resolveSnoozedSeriesCovers'
import { queryKeys } from '../query/queryKeys'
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
    manual_creator_credits: [],
    tags: [],
  }
}

function summary(id: number, cover: string | null) {
  return { id, title: `Series ${id}`, series_cover_image_url: cover }
}

describe('resolveSnoozedSeriesCovers', () => {
  it('returns empty object and makes no request for empty input', async () => {
    const client = new QueryClient()
    const api = { batchGetSummaries: vi.fn() }
    const result = await resolveSnoozedSeriesCovers([], client, api)
    expect(result).toEqual({})
    expect(api.batchGetSummaries).not.toHaveBeenCalled()
  })

  it('makes no request when every snoozed series is already cached', async () => {
    const client = new QueryClient()
    client.setQueryData(queryKeys.thread.list(), [thread(5, 'https://example.com/cached.jpg')])
    const api = { batchGetSummaries: vi.fn() }
    const result = await resolveSnoozedSeriesCovers([5], client, api)
    expect(result).toEqual({
      5: { title: 'Series 5', coverUrl: 'https://example.com/cached.jpg' },
    })
    expect(api.batchGetSummaries).not.toHaveBeenCalled()
  })

  it('resolves one cold snooze with exactly one narrow exact-ID lookup', async () => {
    const client = new QueryClient()
    const api = {
      batchGetSummaries: vi
        .fn()
        .mockResolvedValue({ threads: [summary(3532, 'https://example.com/cold.jpg')] }),
    }
    const result = await resolveSnoozedSeriesCovers([3532], client, api)
    expect(result).toEqual({
      3532: { title: 'Series 3532', coverUrl: 'https://example.com/cold.jpg' },
    })
    expect(api.batchGetSummaries).toHaveBeenCalledTimes(1)
    expect(api.batchGetSummaries).toHaveBeenCalledExactlyOnceWith([3532])
  })

  it('resolves multiple missing IDs, including beyond the first 200 queue rows, in one batch', async () => {
    const client = new QueryClient()
    const api = {
      batchGetSummaries: vi.fn().mockResolvedValue({
        threads: [
          summary(300, 'https://example.com/far.jpg'),
          summary(1, null),
          summary(42, 'https://example.com/42.jpg'),
        ],
      }),
    }
    const result = await resolveSnoozedSeriesCovers([1, 300, 42, 300], client, api)
    expect(result).toEqual({
      1: { title: 'Series 1', coverUrl: null },
      300: { title: 'Series 300', coverUrl: 'https://example.com/far.jpg' },
      42: { title: 'Series 42', coverUrl: 'https://example.com/42.jpg' },
    })
    expect(api.batchGetSummaries).toHaveBeenCalledTimes(1)
    expect(api.batchGetSummaries).toHaveBeenCalledExactlyOnceWith([1, 300, 42])
  })

  it('only asks the server for IDs missing from the cached projection', async () => {
    const client = new QueryClient()
    client.setQueryData(queryKeys.thread.list(), [thread(1, 'https://example.com/cached.jpg')])
    const api = {
      batchGetSummaries: vi
        .fn()
        .mockResolvedValue({ threads: [summary(2, 'https://example.com/fetched.jpg')] }),
    }
    const result = await resolveSnoozedSeriesCovers([1, 2], client, api)
    expect(result).toEqual({
      1: { title: 'Series 1', coverUrl: 'https://example.com/cached.jpg' },
      2: { title: 'Series 2', coverUrl: 'https://example.com/fetched.jpg' },
    })
    expect(api.batchGetSummaries).toHaveBeenCalledExactlyOnceWith([2])
  })

  it('bounds the exact-ID lookup to the browser snooze bound of 200 IDs', async () => {
    const client = new QueryClient()
    const api = {
      batchGetSummaries: vi.fn().mockImplementation(async (ids: number[]) => ({
        threads: ids.map((id) => summary(id, `https://example.com/${id}.jpg`)),
      })),
    }
    const ids = Array.from({ length: 250 }, (_, index) => index + 1)
    const result = await resolveSnoozedSeriesCovers(ids, client, api)
    expect(api.batchGetSummaries).toHaveBeenCalledTimes(1)
    expect(api.batchGetSummaries).toHaveBeenCalledExactlyOnceWith(ids.slice(-200))
    expect(Object.keys(result)).toHaveLength(200)
    expect(result[250]).toEqual({
      title: 'Series 250',
      coverUrl: 'https://example.com/250.jpg',
    })
    expect(result[1]).toBeUndefined()
  })

  it('omits missing or unowned IDs the server does not return', async () => {
    const client = new QueryClient()
    const api = { batchGetSummaries: vi.fn().mockResolvedValue({ threads: [] }) }
    const result = await resolveSnoozedSeriesCovers([999], client, api)
    expect(result).toEqual({})
    expect(api.batchGetSummaries).toHaveBeenCalledExactlyOnceWith([999])
  })

  it('preserves a null cover from the batch response', async () => {
    const client = new QueryClient()
    const api = {
      batchGetSummaries: vi.fn().mockResolvedValue({ threads: [summary(42, null)] }),
    }
    const result = await resolveSnoozedSeriesCovers([42], client, api)
    expect(result).toEqual({ 42: { title: 'Series 42', coverUrl: null } })
  })

  it('returns the corrected cover after planner and Queue caches are invalidated', async () => {
    const client = new QueryClient()
    const queueListKey = queryKeys.queue.list({ sort: 'position', pageSize: 200 })
    // Seed the stale cover in both cached projections the resolver reads.
    client.setQueryData(queryKeys.thread.list(), [thread(7, 'https://example.com/old.jpg')])
    client.setQueryData(queueListKey, {
      pages: [
        {
          threads: [thread(7, 'https://example.com/old.jpg')],
          next_page_token: null,
          active_count: 1,
          filtered_count: 1,
        },
      ],
      pageParams: [undefined],
    })
    const api = {
      batchGetSummaries: vi
        .fn()
        .mockResolvedValue({ threads: [summary(7, 'https://example.com/corrected.jpg')] }),
    }
    // While both projections are still valid, the cached cover wins and no
    // request is made.
    const cached = await resolveSnoozedSeriesCovers([7], client, api)
    expect(cached).toEqual({
      7: { title: 'Series 7', coverUrl: 'https://example.com/old.jpg' },
    })
    expect(api.batchGetSummaries).not.toHaveBeenCalled()

    // Invalidation retains the payload in TanStack Query; the resolver must
    // not treat either retained projection as authoritative afterwards.
    await client.invalidateQueries({ queryKey: queryKeys.thread.list(), exact: true })
    await client.invalidateQueries({ queryKey: queryKeys.queue.pages() })
    expect(client.getQueryState(queryKeys.thread.list())?.isInvalidated).toBe(true)
    expect(client.getQueryState(queueListKey)?.isInvalidated).toBe(true)

    const corrected = await resolveSnoozedSeriesCovers([7], client, api)
    expect(corrected).toEqual({
      7: { title: 'Series 7', coverUrl: 'https://example.com/corrected.jpg' },
    })
    expect(api.batchGetSummaries).toHaveBeenCalledTimes(1)
    expect(api.batchGetSummaries).toHaveBeenCalledExactlyOnceWith([7])
  })
})
