import { beforeEach, expect, it, vi } from 'vitest'
import { createRollApi } from '../services/api-roll'
import { createHttpClientStub } from './httpClientStub'

const client = createHttpClientStub()

const filters = {
  include_mode: 'all' as const,
  include_tags: [],
  exclude_tags: [],
  active: true,
}

beforeEach(() => {
  client.get.mockReset().mockResolvedValue(filters)
  client.patch.mockReset().mockResolvedValue(filters)
})

it('reads and replaces the persistent Roll tag constraint at the v2 singleton path (#5962)', async () => {
  const api = createRollApi(client)

  await expect(api.tagFilters()).resolves.toEqual(filters)
  expect(client.get).toHaveBeenCalledWith('/v2/roll/tagFilters')

  const payload = {
    include_mode: 'any' as const,
    include_tag_ids: [4, 9],
    exclude_tag_ids: [12],
  }
  await expect(api.updateTagFilters(payload)).resolves.toEqual(filters)
  expect(client.patch).toHaveBeenCalledWith('/v2/roll/tagFilters', payload)
  expect(client.post).not.toHaveBeenCalledWith('/v2/roll/tagFilters', expect.anything())
})
