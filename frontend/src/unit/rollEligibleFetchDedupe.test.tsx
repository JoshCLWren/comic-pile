import { act, render, renderHook, waitFor } from '../test/renderWithQueryClient'
import { beforeEach, expect, it, vi } from 'vitest'
import { useReroll } from '../hooks/useRoll'
import { useRollEligibleIssueIds } from '../hooks/useRollResources'
import { queryClient } from '../query/queryClient'
import { readRollSnoozes, rollApi, writeRollSnoozes } from '../services/api-roll'
import {
  rollResourcesApi,
  type EligibleIssueIdsResponse,
  type RollResourcesApi,
} from '../services/rollResourcesApi'
import type { RollResponse } from '../types'

function eligible(): EligibleIssueIdsResponse {
  return {
    die: 6,
    graph_status: 'ok',
    pool_reason: 'ready',
    thread_ids: [],
    issue_ids: [],
    face_plan: {
      die: 6,
      comic_count: 0,
      requires_roll: false,
      resolving_faces: [],
      faces: [],
    },
  }
}

const offer: RollResponse = {
  thread_id: 42, title: 'Starman', issues_remaining: 3, queue_position: 1,
  die_size: 6, result: 1, offset: 0, snoozed_count: 1, issue_id: 601,
  issue_number: '61', next_issue_id: null, next_issue_number: null,
  total_issues: 80, reading_progress: null, face_landings: [1],
  resolving_face: 1, direct_face: 1,
}

beforeEach(() => {
  queryClient.clear()
  writeRollSnoozes([])
})

function countingApi() {
  const api: RollResourcesApi = {
    ...rollResourcesApi,
    eligibleIssueIds: vi.fn(async () => eligible()),
  }
  const count = () => vi.mocked(api.eligibleIssueIds).mock.calls.length
  return { api, count }
}

it('two Roll consumers share one eligible-issue-ids fetch (#7492)', async () => {
  const { api, count } = countingApi()
  function TwoConsumers() {
    useRollEligibleIssueIds(api)
    useRollEligibleIssueIds(api)
    return null
  }
  const view = render(<TwoConsumers />)
  try {
    await waitFor(() => expect(count()).toBe(1))
  } finally {
    view.unmount()
  }
})

it('one eligible-issue-ids fetch per reroll that moves the browser snooze list (#7492)', async () => {
  writeRollSnoozes([])
  const { api, count } = countingApi()
  // The real offer client appends the passed series to the browser cookie
  // before its onSuccess cache effects run.
  const reroll = vi.fn(async () => {
    writeRollSnoozes([...readRollSnoozes(), 7])
    return offer
  })
  const { result } = renderHook(() => ({
    eligible: useRollEligibleIssueIds(api),
    reroll: useReroll({ ...rollApi, reroll }),
  }))
  await waitFor(() => expect(result.current.eligible.data).toBeDefined())
  const before = count()

  await act(async () => {
    await result.current.reroll.mutate(7)
  })
  // The offer itself reads nothing; the page reads the pool once the result
  // shows (#7511).
  expect(count()).toBe(before)
  act(() => {
    result.current.reroll.refreshPoolAfterResult()
  })

  await waitFor(() => expect(count()).toBe(before + 1))
  // Give any superseded key or second observer a turn to fetch; none may.
  await act(async () => {
    await Promise.resolve()
  })
  expect(count()).toBe(before + 1)
})
