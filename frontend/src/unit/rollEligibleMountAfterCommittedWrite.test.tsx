import { renderHook, waitFor } from '../test/renderWithQueryClient'
import { beforeEach, expect, it, vi } from 'vitest'
import { useRollEligibleIssueIds } from '../hooks/useRollResources'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import { markRollCommittedWrite } from '../query/rollCacheEffects'
import { writeRollSnoozes } from '../services/api-roll'
import {
  rollResourcesApi,
  type EligibleIssueIdsResponse,
  type RollResourcesApi,
} from '../services/rollResourcesApi'

function eligible(issueIds: number[]): EligibleIssueIdsResponse {
  return {
    die: 6,
    graph_status: 'ok',
    pool_reason: 'ready',
    thread_ids: issueIds.map((id) => id * 10),
    issue_ids: issueIds,
    face_plan: { die: 6, comic_count: 0, requires_roll: false, resolving_faces: [], faces: [] },
  }
}

function countingApi() {
  const api: RollResourcesApi = { ...rollResourcesApi, eligibleIssueIds: vi.fn(async () => eligible([2])) }
  return { api, count: () => vi.mocked(api.eligibleIssueIds).mock.calls.length }
}

beforeEach(() => {
  queryClient.clear()
  writeRollSnoozes([])
})

it('mounts on a fresh pool read when a committed write is newer than the cached read (#7511)', async () => {
  queryClient.setQueryData(queryKeys.roll.eligibleIssueIdsAll(), eligible([1, 2]))
  // The offer committed after that read, and the page left before the result
  // read the pool, so the cached pool is pre-write state.
  await new Promise((resolve) => setTimeout(resolve, 2))
  markRollCommittedWrite(queryClient)
  const { api, count } = countingApi()
  const { result } = renderHook(() => useRollEligibleIssueIds(api))
  await waitFor(() => expect(count()).toBe(1))
  await waitFor(() => expect(result.current.data?.issue_ids).toEqual([2]))
})

it('keeps a fresh cached read on mount when no write followed it', async () => {
  markRollCommittedWrite(queryClient)
  await new Promise((resolve) => setTimeout(resolve, 2))
  queryClient.setQueryData(queryKeys.roll.eligibleIssueIdsAll(), eligible([1, 2]))
  const { api, count } = countingApi()
  const { result } = renderHook(() => useRollEligibleIssueIds(api))
  expect(result.current.data?.issue_ids).toEqual([1, 2])
  await new Promise((resolve) => setTimeout(resolve, 20))
  expect(count()).toBe(0)
})
