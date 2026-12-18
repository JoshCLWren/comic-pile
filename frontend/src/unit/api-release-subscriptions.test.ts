import { describe, expect, it } from 'vitest'
import type { components } from '../generated/openapi'
import { createReleaseSubscriptionsApi } from '../services/api-release-subscriptions'
import { createHttpClientStub } from './httpClientStub'

const asOf = '2026-12-18T09:00:00Z'

describe('Reading List manual release sync', () => {
  it('reads persisted status without adding query parameters', async () => {
    const client = createHttpClientStub()
    const status: components['schemas']['SyncStatusResponse'] = {
      total_sources: 1,
      enabled_sources: 1,
      sources: [{
        id: 7,
        reading_list_id: 9,
        thread_id: 11,
        external_identity_id: 13,
        provider_volume_id: '4050-17',
        enabled: true,
        last_synced_at: asOf,
      }],
    }
    client.get.mockResolvedValueOnce(status)

    await expect(createReleaseSubscriptionsApi(client).syncStatus()).resolves.toEqual(status)
    expect(client.get).toHaveBeenCalledTimes(1)
    expect(client.get).toHaveBeenCalledWith('/v2/releases/sync/status', {})
  })

  it('posts the requested boundary and refresh flag and returns the full report', async () => {
    const client = createHttpClientStub()
    const report: components['schemas']['SyncResponse'] = {
      success: true,
      message: 'One issue added',
      result: {
        total_sources: 1,
        enabled_sources: 1,
        checked_sources: 1,
        successful_sources: 1,
        failed_sources: 0,
        issues_checked: 1,
        created_issues: 1,
        reused_issues: 0,
        future_skips: 0,
        unknown_date_skips: 0,
        conflicts: 0,
        issue_failures: 0,
        failures: [],
      },
    }
    client.post.mockResolvedValueOnce(report)

    await expect(createReleaseSubscriptionsApi(client).runSync(asOf)).resolves.toEqual(report)
    expect(client.post).toHaveBeenCalledTimes(1)
    expect(client.post).toHaveBeenCalledWith('/v2/releases/sync/runs', {
      as_of: asOf,
      refresh: true,
    })
  })

  it('propagates a manual sync rejection without replacing it', async () => {
    const client = createHttpClientStub()
    const error = new Error('Invalid release boundary')
    client.post.mockRejectedValueOnce(error)

    await expect(createReleaseSubscriptionsApi(client).runSync(asOf)).rejects.toBe(error)
  })
})
