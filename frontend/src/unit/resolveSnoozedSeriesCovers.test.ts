import { QueryClient } from '@tanstack/react-query'
import { describe, expect, it, vi } from 'vitest'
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
})