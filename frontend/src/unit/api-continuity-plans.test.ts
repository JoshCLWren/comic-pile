import { beforeEach, describe, expect, it } from 'vitest'

import {
  createContinuityPlansApi,
  readingPlanModeLabel,
  readingPlanSourceNames,
  resolvedOwnedReadingListId,
} from '../services/api-continuity-plans'
import { createHttpClientStub } from './httpClientStub'

const client = createHttpClientStub()
const continuityPlansApi = createContinuityPlansApi(client)

const basePlan = {
  id: 12,
  user_id: 1,
  name: 'Kirby lane',
  ordering_mode: 'strict_sequential' as const,
  lanes: [{ id: 'main', name: 'Reading order', order: 0 }],
  nodes: [
    { id: 'issue-40', node_type: 'issue' as const, ref_id: 40, lane_id: 'main', position: 0 },
    { id: 'crossover-8', node_type: 'crossover' as const, ref_id: 8, lane_id: 'main', position: 1 },
  ],
  created_at: '2026-08-12T00:00:00Z',
  updated_at: '2026-08-12T00:00:00Z',
}

beforeEach(() => {
  client.get.mockReset()
  client.post.mockReset()
  client.put.mockReset()
  client.delete.mockReset()
})

describe('continuityPlansApi', () => {
  it('labels ordering modes with reader-facing Strict and Informational terms', () => {
    expect(readingPlanModeLabel('strict_sequential')).toBe('Strict')
    expect(readingPlanModeLabel('informational')).toBe('Informational')
  })

  it('creates a strict-sequential plan', async () => {
    client.post.mockResolvedValueOnce(basePlan)

    await expect(continuityPlansApi.create({
      name: 'Kirby lane',
      ordering_mode: 'strict_sequential',
      lanes: basePlan.lanes,
      nodes: basePlan.nodes,
    })).resolves.toEqual(basePlan)

    expect(client.post).toHaveBeenCalledWith('/v2/continuity-plans/', {
      name: 'Kirby lane',
      ordering_mode: 'strict_sequential',
      lanes: basePlan.lanes,
      nodes: basePlan.nodes,
    })
  })

  it('forwards an explicit authoritative Reading List association when following a volume', async () => {
    const payload = {
      plan_id: 12,
      thread_id: 4,
      external_identity_id: 77,
      custom_cbl_list_id: 34,
    }
    const source = {
      id: 901,
      plan_id: 12,
      custom_cbl_list_id: 34,
      thread_id: 4,
      external_identity_id: 77,
      provider: 'comicvine',
      provider_volume_id: '4050-77',
      provider_title: 'X-Men',
      enabled: true,
      last_synced_at: null,
      created_at: '2026-11-23T00:00:00Z',
      updated_at: '2026-11-23T00:00:00Z',
    }
    client.post.mockResolvedValueOnce(source)

    await expect(continuityPlansApi.createReleaseSource(payload)).resolves.toEqual(source)
    expect(client.post).toHaveBeenCalledWith('/v2/continuity-plans/release-sources/', payload)
  })

  it('loads a plan by id', async () => {
    client.get.mockResolvedValueOnce(basePlan)

    await expect(continuityPlansApi.get(12)).resolves.toEqual(basePlan)

    expect(client.get).toHaveBeenCalledWith('/v2/continuity-plans/12')
  })

  it('loads the reader view by id', async () => {
    const reader = {
      plan_id: 12,
      name: 'Kirby lane',
      ordering_mode: 'informational' as const,
      progress: { total_issues: 2, read_issues: 1 },
      available_now: [],
      blocked_next: [],
      lanes: [],
      sources: [],
    }
    client.get.mockResolvedValueOnce(reader)

    await expect(continuityPlansApi.getReader(12)).resolves.toEqual(reader)
    expect(client.get).toHaveBeenCalledWith('/v2/continuity-plans/12/reader')
  })

  it('replaces a plan with a full ordered payload', async () => {
    client.put.mockResolvedValueOnce(basePlan)

    await expect(continuityPlansApi.update(12, {
      name: 'Kirby lane',
      ordering_mode: 'strict_sequential',
      lanes: basePlan.lanes,
      nodes: basePlan.nodes,
    })).resolves.toEqual(basePlan)

    expect(client.put).toHaveBeenCalledWith('/v2/continuity-plans/12', {
      name: 'Kirby lane',
      ordering_mode: 'strict_sequential',
      lanes: basePlan.lanes,
      nodes: basePlan.nodes,
    })
  })

  it('creates a parallel-lane informational plan', async () => {
    const parallelPlan = {
      ...basePlan,
      ordering_mode: 'informational' as const,
      lanes: [
        { id: 'era-a', name: 'Era A', order: 0 },
        { id: 'era-b', name: 'Era B', order: 1 },
      ],
      nodes: [
        { id: 'a-40', node_type: 'issue' as const, ref_id: 40, lane_id: 'era-a', position: 0 },
        { id: 'b-8', node_type: 'crossover' as const, ref_id: 8, lane_id: 'era-b', position: 0 },
      ],
    }
    client.post.mockResolvedValueOnce(parallelPlan)

    await expect(continuityPlansApi.create({
      name: 'Parallel plan',
      ordering_mode: 'informational',
      lanes: parallelPlan.lanes,
      nodes: parallelPlan.nodes,
    })).resolves.toEqual(parallelPlan)

    expect(client.post).toHaveBeenCalledWith('/v2/continuity-plans/', {
      name: 'Parallel plan',
      ordering_mode: 'informational',
      lanes: parallelPlan.lanes,
      nodes: parallelPlan.nodes,
    })
  })
})

describe('resolvedOwnedReadingListId (#6556)', () => {
  const source = (raw_source_path: string, display_name: string | null) => ({
    id: 1, raw_source_path, display_name, repository: null, source_path: null,
    revision_sha: null, content_hash: null, adopted_at: null, recorded_at: '2026-01-01T00:00:00Z',
  })

  it('uses the reader-resolved id even when the linked source keeps its original CBL path', () => {
    const view = { reading_list_id: 11000009, sources: [source('DC/Absolute Universe.cbl', 'Absolute Universe')] }
    expect(resolvedOwnedReadingListId(view)).toBe(11000009)
    expect(readingPlanSourceNames(view)['custom-cbl:11000009']).toBe('Absolute Universe')
  })

  it('never parses an id out of a raw source path', () => {
    const view = { reading_list_id: 11000009, sources: [source('custom-cbl:9999', 'Absolute Universe')] }
    expect(resolvedOwnedReadingListId(view)).toBe(11000009)
  })

  it('fails closed without an owner-resolved source or a valid id', () => {
    expect(resolvedOwnedReadingListId({ reading_list_id: 9999, sources: [source('custom-cbl:9999', null)] })).toBeNull()
    expect(resolvedOwnedReadingListId({ reading_list_id: null, sources: [source('custom-cbl:2', 'Mine')] })).toBeNull()
    expect(resolvedOwnedReadingListId({ reading_list_id: 0, sources: [source('x.cbl', 'Mine')] })).toBeNull()
    expect(resolvedOwnedReadingListId({ reading_list_id: 1.5, sources: [source('x.cbl', 'Mine')] })).toBeNull()
  })
})
