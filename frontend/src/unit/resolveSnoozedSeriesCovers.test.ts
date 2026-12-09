import { QueryClient } from '@tanstack/react-query'
import { describe, expect, it, vi } from 'vitest'
import type { InfiniteData } from '@tanstack/react-query'
import { queryKeys } from '../query/queryKeys'
import { resolveSnoozedSeriesCovers } from '../pages/RollPage/resolveSnoozedSeriesCovers'
import type { ThreadListItem, ThreadListResponse } from '../types'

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

function listApi(threads: ThreadListItem[] = []) {
  return { list: vi.fn().mockResolvedValue({ threads, next_page_token: null }) }
}

describe('resolveSnoozedSeriesCovers', () => {
  it('does not make any request for an empty shelf', async () => {
    const client = new QueryClient()
    const api = listApi()
    expect(await resolveSnoozedSeriesCovers([], client, api)).toEqual({})
    expect(api.list).not.toHaveBeenCalled()
  })

  it('reuses fresh planner series and does not issue a redundant network request', async () => {
    const client = new QueryClient()
    const api = listApi()
    client.setQueryData(queryKeys.thread.list(), [thread(7, 'https://example.test/plan.jpg')])
    expect(await resolveSnoozedSeriesCovers([7], client, api)).toEqual({
      7: { title: 'Series 7', coverUrl: 'https://example.test/plan.jpg' },
    })
    expect(api.list).not.toHaveBeenCalled()
  })

  it('prefers a newer cached Queue cover over an earlier planner projection', async () => {
    const client = new QueryClient()
    const api = listApi()
    const now = Date.now()
    client.setQueryData(queryKeys.thread.list(), [thread(7, 'https://example.test/old.jpg')], {
      updatedAt: now - 10_000,
    })
    client.setQueryData(
      queryKeys.queue.list({ sort: 'position', pageSize: 100 }),
      {
        pages: [{ threads: [thread(7, 'https://example.test/new.jpg')] }],
        pageParams: [null],
      } satisfies InfiniteData<ThreadListResponse>,
      { updatedAt: now - 500 },
    )
    expect(await resolveSnoozedSeriesCovers([7], client, api)).toEqual({
      7: { title: 'Series 7', coverUrl: 'https://example.test/new.jpg' },
    })
    expect(api.list).not.toHaveBeenCalled()
  })

  it('rejects invalidated sources and uses just one first-page lookup for unresolved rows', async () => {
    const client = new QueryClient()
    const api = listApi([thread(8, 'https://example.test/fresh.jpg')])
    client.setQueryData(queryKeys.thread.list(), [thread(8, 'https://example.test/removed.jpg')])
    await client.invalidateQueries({ queryKey: queryKeys.thread.list() })
    const result = await resolveSnoozedSeriesCovers([8, 900], client, api)
    expect(result).toEqual({ 8: { title: 'Series 8', coverUrl: 'https://example.test/fresh.jpg' } })
    expect(api.list).toHaveBeenCalledTimes(1)
    expect(api.list).toHaveBeenCalledExactlyOnceWith({ page_size: 200 })
  })

  it('ignores expired cache data and keeps a shared placeholder when no cover exists', async () => {
    const client = new QueryClient()
    const api = listApi([thread(9, null)])
    client.setQueryData(queryKeys.thread.list(), [thread(9, 'https://example.test/stale.jpg')], {
      updatedAt: Date.now() - 120_000,
    })
    expect(await resolveSnoozedSeriesCovers([9], client, api)).toEqual({
      9: { title: 'Series 9', coverUrl: null },
    })
    expect(api.list).toHaveBeenCalledTimes(1)
  })

  it('reuses multi-page Queue cache without a sequential HTTP waterfall', async () => {
    const client = new QueryClient()
    const api = listApi()
    client.setQueryData(
      queryKeys.queue.list({ sort: 'position', pageSize: 100 }),
      {
        pages: [
          { threads: [thread(1, 'https://example.test/first.jpg')] },
          { threads: [thread(90, 'https://example.test/later.jpg')] },
        ],
        pageParams: [null, 'next'],
      } satisfies InfiniteData<ThreadListResponse>,
    )
    expect(await resolveSnoozedSeriesCovers([90], client, api)).toEqual({
      90: { title: 'Series 90', coverUrl: 'https://example.test/later.jpg' },
    })
    expect(api.list).not.toHaveBeenCalled()
  })

  it('fetches from API when data is not in cache', async () => {
    const client = new QueryClient()
    const threads = [thread(1, 'https://example.com/cover.jpg')]
    const api = listApi(threads)
    const result = await resolveSnoozedSeriesCovers([1], client, api)
    expect(result).toEqual({
      1: { title: 'Series 1', coverUrl: 'https://example.com/cover.jpg' },
    })
    expect(api.list).toHaveBeenCalledExactlyOnceWith({ page_size: 200 })
  })

  it('returns title and coverUrl for snoozed series from API', async () => {
    const client = new QueryClient()
    const threads = [thread(42, null)] // No cover
    const api = listApi(threads)
    const result = await resolveSnoozedSeriesCovers([42], client, api)
    expect(result).toEqual({
      42: { title: 'Series 42', coverUrl: null },
    })
    expect(api.list).toHaveBeenCalledExactlyOnceWith({ page_size: 200 })
  })

  it('returns correct coverUrl for snoozed series with cover', async () => {
    const client = new QueryClient()
    const threads = [thread(7, 'https://example.test/plan.jpg')]
    const api = listApi(threads)
    const result = await resolveSnoozedSeriesCovers([7], client, api)
    expect(result).toEqual({
      7: { title: 'Series 7', coverUrl: 'https://example.test/plan.jpg' },
    })
    expect(api.list).toHaveBeenCalledExactlyOnceWith({ page_size: 200 })
  })
})
