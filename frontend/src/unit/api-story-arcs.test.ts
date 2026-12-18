import { beforeEach, describe, expect, it } from 'vitest'

import { createStoryArcsApi } from '../services/api-story-arcs'
import { createHttpClientStub } from './httpClientStub'

const client = createHttpClientStub()
const storyArcsApi = createStoryArcsApi(client)

beforeEach(() => {
  client.get.mockReset()
  client.post.mockReset()
})

describe('storyArcsApi', () => {
  it('lists story-arc groups with bounded pagination', async () => {
    const page = {
      groups: [
        {
          comicvine_arc_id: 10,
          name: 'Arc Ten',
          members: [],
          total_reference_count: 3,
          owned_reference_count: 2,
          unowned_reference_count: 1,
          reference_limit_reached: false,
          order_known: true,
          revision: 'abc',
        },
      ],
      next_page_token: 'MQ',
    }
    client.get.mockResolvedValueOnce(page)

    await expect(storyArcsApi.listGroups({ page_size: 1, page_token: null })).resolves.toEqual(page)
    expect(client.get).toHaveBeenCalledWith('/v2/storyArcGroups', {
      params: { page_size: 1 },
    })
  })

  it('passes the opaque next page token without a page size when none was supplied', async () => {
    const page = { groups: [], next_page_token: null }
    client.get.mockResolvedValueOnce(page)

    await expect(storyArcsApi.listGroups({ page_token: 'MQ' })).resolves.toEqual(page)
    expect(client.get).toHaveBeenCalledWith('/v2/storyArcGroups', {
      params: { page_token: 'MQ' },
    })
  })

  it('posts the reviewed arc revision and order without creating anything implicitly', async () => {
    const payload = {
      comicvine_arc_id: 10,
      confirm: true,
      expected_revision: 'abc',
      issue_ids: [2, 1],
    }
    const list = {
      id: 7,
      user_id: 1,
      name: 'Story Arc: Arc Ten',
      description: null,
      mode: 'loose',
      issue_count: 2,
      created_at: '2026-11-29T00:00:00Z',
      updated_at: '2026-11-29T00:00:00Z',
      entries: [],
    }
    client.post.mockResolvedValueOnce(list)

    await expect(storyArcsApi.createReadingList(payload)).resolves.toEqual(list)
    expect(client.post).toHaveBeenCalledWith('/v2/storyArcGroups:createReadingList', payload)
  })
})
