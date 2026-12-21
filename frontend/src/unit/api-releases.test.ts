import { describe, expect, it } from 'vitest'

import { createReleasesApi } from '../services/api-releases'
import { createHttpClientStub } from './httpClientStub'

const client = createHttpClientStub()
const releasesApi = createReleasesApi(client)

describe('releasesApi', () => {
  it('uses the public release-list defaults', async () => {
    const payload = { releases: [], total: 0, limit: 20, next_cursor: null }
    client.get.mockResolvedValue(payload)

    await expect(releasesApi.list()).resolves.toEqual(payload)
    expect(client.get).toHaveBeenCalledWith('/v2/releases', {
      params: { limit: 20 },
    })
  })

  it('passes the opaque keyset cursor through to the release API', async () => {
    const payload = { releases: [], total: 75, limit: 50, next_cursor: 'cursor-2' }
    client.get.mockResolvedValue(payload)

    await expect(releasesApi.list(50, 'cursor-1')).resolves.toEqual(payload)
    expect(client.get).toHaveBeenCalledWith('/v2/releases', {
      params: { limit: 50, cursor: 'cursor-1' },
    })
  })
})
