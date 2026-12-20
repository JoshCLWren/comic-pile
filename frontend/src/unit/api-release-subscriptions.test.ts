import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { components } from '../generated/openapi'
import { createReleaseSubscriptionsApi } from '../services/api-release-subscriptions'
import { createHttpClientStub } from './httpClientStub'

const asOf = '2026-12-18T09:00:00Z'
const client = createHttpClientStub()
const releaseSubscriptions = createReleaseSubscriptionsApi(client)

beforeEach(() => {
  vi.clearAllMocks()
})

describe('Reading List release sources', () => {
  it('lists followed sources and candidates by Reading List id', async () => {
    const source: components['schemas']['ReadingListReleaseSource'] = {
      source_id: 4,
      list_id: 9,
      thread_id: 11,
      external_identity_id: 13,
      provider_volume_id: '4050-17',
      enabled: true,
    }
    const candidates: components['schemas']['ReadingListReleaseCandidatesResponse'] = {
      candidates: [],
    }
    client.get.mockResolvedValueOnce([source]).mockResolvedValueOnce(candidates)

    await expect(releaseSubscriptions.list(9)).resolves.toEqual([source])
    await expect(releaseSubscriptions.candidates(9)).resolves.toEqual(candidates)

    expect(client.get).toHaveBeenNthCalledWith(1, '/v2/releases/sources', {
      params: { list_id: 9 },
    })
    expect(client.get).toHaveBeenNthCalledWith(2, '/v2/releases/sources/candidates', {
      params: { list_id: 9 },
    })
  })

  it('follows, pauses and removes one source by its id', async () => {
    const source: components['schemas']['ReadingListReleaseSource'] = {
      source_id: 4,
      list_id: 9,
      thread_id: 11,
      external_identity_id: 13,
      provider_volume_id: '4050-17',
      enabled: true,
    }
    client.post.mockResolvedValueOnce(source)
    client.patch.mockResolvedValueOnce({ ...source, enabled: false })
    client.delete.mockResolvedValueOnce(undefined)

    await releaseSubscriptions.follow({
      list_id: 9,
      thread_id: 11,
      external_identity_id: 13,
    })
    await releaseSubscriptions.setEnabled(4, false)
    await releaseSubscriptions.remove(4)

    expect(client.post).toHaveBeenCalledWith('/v2/releases/sources', {
      list_id: 9,
      thread_id: 11,
      external_identity_id: 13,
    })
    expect(client.patch).toHaveBeenCalledWith('/v2/releases/sources/4', { enabled: false })
    expect(client.delete).toHaveBeenCalledWith('/v2/releases/sources/4', { data: undefined })
  })
})

describe('Thread release follows', () => {
  it('reads, follows and unfollows the thread by id', async () => {
    const state: components['schemas']['ThreadReleaseFollow'] = {
      thread_id: 42,
      eligible: true,
      following: false,
      enabled: false,
    }
    client.get.mockResolvedValueOnce(state)
    client.put.mockResolvedValueOnce({ ...state, following: true, enabled: true })
    client.delete.mockResolvedValueOnce(undefined)

    await expect(releaseSubscriptions.threadFollow(42)).resolves.toEqual(state)
    await releaseSubscriptions.followThread(42)
    await releaseSubscriptions.unfollowThread(42)

    expect(client.get).toHaveBeenCalledWith('/v2/threads/42/release-follow', {})
    expect(client.put).toHaveBeenCalledWith('/v2/threads/42/release-follow', undefined)
    expect(client.delete).toHaveBeenCalledWith('/v2/threads/42/release-follow', {
      data: undefined,
    })
  })
})

describe('Reading List manual release sync', () => {
  it('reads persisted status without adding query parameters', async () => {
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

    await expect(releaseSubscriptions.syncStatus()).resolves.toEqual(status)
    expect(client.get).toHaveBeenCalledTimes(1)
    expect(client.get).toHaveBeenCalledWith('/v2/releases/sync/status', {})
  })

  it('posts the requested boundary and refresh flag and returns the full report', async () => {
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

    await expect(releaseSubscriptions.runSync(asOf)).resolves.toEqual(report)
    expect(client.post).toHaveBeenCalledTimes(1)
    expect(client.post).toHaveBeenCalledWith('/v2/releases/sync/runs', {
      as_of: asOf,
      refresh: true,
    })
  })

  it('propagates a manual sync rejection without replacing it', async () => {
    const error = new Error('Invalid release boundary')
    client.post.mockRejectedValueOnce(error)

    await expect(releaseSubscriptions.runSync(asOf)).rejects.toBe(error)
  })
})
