import { renderHook, waitFor } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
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
  // Only the clock is fake, so each step sets an exact time and the order of
  // the cached read and the committed write never depends on real time.
  vi.useFakeTimers({ toFake: ['Date'] })
  vi.setSystemTime(1_000)
  queryClient.clear()
  writeRollSnoozes([])
})

afterEach(() => {
  vi.useRealTimers()
})

it('mounts on a fresh pool read when a committed write is newer than the cached read (#7511)', async () => {
  queryClient.setQueryData(queryKeys.roll.eligibleIssueIdsAll(), eligible([1, 2]))
  // The offer committed after that read, and the page left before the result
  // read the pool, so the cached pool is pre-write state.
  vi.setSystemTime(1_002)
  markRollCommittedWrite(queryClient)
  const { api, count } = countingApi()
  const { result } = renderHook(() => useRollEligibleIssueIds(api))
  await waitFor(() => expect(count()).toBe(1))
  await waitFor(() => expect(result.current.data?.issue_ids).toEqual([2]))
})

it('keeps a fresh cached read on mount when no write followed it', async () => {
  markRollCommittedWrite(queryClient)
  vi.setSystemTime(1_002)
  queryClient.setQueryData(queryKeys.roll.eligibleIssueIdsAll(), eligible([1, 2]))
  const { api, count } = countingApi()
  const { result } = renderHook(() => useRollEligibleIssueIds(api))
  expect(result.current.data?.issue_ids).toEqual([1, 2])
  await waitFor(() => expect(result.current.isFetching).toBe(false))
  expect(count()).toBe(0)
})
