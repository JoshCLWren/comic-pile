import { describe, expect, expectTypeOf, it } from 'vitest'

import type { components } from '../generated/openapi'
import { ACTIVITY_PAGE_SIZE, createActivityApi, type ActivityItem } from '../services/api-activity'
import { createHttpClientStub } from './httpClientStub'

type ListActivityResponse = components['schemas']['ActivityResponse']

const client = createHttpClientStub()
const activityApi = createActivityApi(client)

const item: ActivityItem = {
  event_id: 1050512,
  type: 'snooze',
  timestamp: '2026-11-08T15:46:25.515000Z',
  die_before: 6,
  die_after: 8,
  rating: null,
  issue_id: null,
  thread_id: 3153,
  thread_title: 'Saga',
  issue_number: null,
  session_id: null,
}

function response(overrides: Partial<ListActivityResponse> = {}): ListActivityResponse {
  return {
    activities: [item],
    events: [item],
    items: [item],
    next_page_token: 'page-2',
    next_cursor: 'page-2',
    ...overrides,
  }
}

describe('activityApi', () => {
  it('reads the first page from the native owner-scoped activity resource', async () => {
    client.get.mockResolvedValue(response())

    await expect(activityApi.list()).resolves.toEqual({
      items: [item],
      next_page_token: 'page-2',
    })
    expect(client.get).toHaveBeenCalledWith('/v2/activity', {
      params: { limit: ACTIVITY_PAGE_SIZE },
    })
  })

  it('forwards the opaque continuation token instead of a client-built cursor', async () => {
    client.get.mockResolvedValue(response({ next_page_token: null, next_cursor: null }))

    await expect(activityApi.list('page-2')).resolves.toEqual({
      items: [item],
      next_page_token: null,
    })
    expect(client.get).toHaveBeenCalledWith('/v2/activity', {
      params: { limit: ACTIVITY_PAGE_SIZE, page_token: 'page-2' },
    })
  })

  it('publishes the continuation token and nullable row fields as always present', () => {
    expectTypeOf<ListActivityResponse['next_page_token']>().toEqualTypeOf<string | null>()
    expectTypeOf<ActivityItem['thread_title']>().toEqualTypeOf<string | null>()
    // @ts-expect-error the handler always serializes next_page_token, so a page cannot omit it
    const missing: ListActivityResponse = { activities: [], events: [], items: [], next_cursor: null }
    expect(missing.items).toEqual([])
  })

  it('forwards combined filters and the reader timezone to the native resource', async () => {
    client.get.mockResolvedValue(response())

    await activityApi.list(null, {
      q: '  saga  ',
      series: ' Paper Girls ',
      type: ' RATE ',
      dateFrom: '2026-11-08',
      dateTo: '2026-11-09',
    })

    expect(client.get).toHaveBeenCalledWith('/v2/activity', {
      params: {
        limit: ACTIVITY_PAGE_SIZE,
        q: 'saga',
        series: 'Paper Girls',
        type: 'rate',
        date_from: '2026-11-08',
        date_to: '2026-11-09',
        timezone: expect.any(String),
      },
    })
  })

  it('sends date bounds only for the side the reader supplied', async () => {
    client.get.mockResolvedValue(response())

    await activityApi.list(null, {
      q: '',
      series: '',
      type: '',
      dateFrom: '2026-11-08',
      dateTo: '',
    })

    expect(client.get).toHaveBeenCalledWith('/v2/activity', {
      params: {
        limit: ACTIVITY_PAGE_SIZE,
        date_from: '2026-11-08',
        timezone: expect.any(String),
      },
    })
  })
})
