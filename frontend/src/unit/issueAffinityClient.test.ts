import { describe, expect, it } from 'vitest'

import { queryKeys } from '../query/queryKeys'
import { createIssuesApi } from '../services/api-issues'
import { createHttpClientStub } from './httpClientStub'

describe('issuesApi.getAffinity (#7023)', () => {
  it('requests the exact-issue affinity operation with the int4 id in the path', async () => {
    const client = createHttpClientStub()
    const response = { status: 'insufficient_history', estimate: null }
    client.get.mockResolvedValue(response)
    const api = createIssuesApi(client)

    await expect(api.getAffinity(42)).resolves.toEqual(response)
    expect(client.get).toHaveBeenCalledTimes(1)
    expect(client.get.mock.calls[0]?.[0]).toBe('/v2/issues/42/affinity')
  })

  it('passes the maximum int4 id through unchanged', async () => {
    const client = createHttpClientStub()
    const api = createIssuesApi(client)

    await api.getAffinity(2147483647)
    expect(client.get.mock.calls[0]?.[0]).toBe('/v2/issues/2147483647/affinity')
  })

  it('uses the canonical affinity query keys', () => {
    expect(queryKeys.affinity.all).toEqual(['affinity'])
    expect(queryKeys.affinity.detail(7, 81)).toEqual(['affinity', 7, 81])
    expect(queryKeys.affinity.detail(7, 81)).not.toEqual(queryKeys.affinity.detail(7, 82))
  })
})
