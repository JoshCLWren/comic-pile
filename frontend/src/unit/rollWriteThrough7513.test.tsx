import { type ReactNode } from 'react'
import { QueryClientProvider } from '@tanstack/react-query'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { act, renderHook, waitFor } from '../test/renderWithQueryClient'
import { useReroll, useUnsnooze } from '../hooks/useRoll'
import { useRollDieState, useRollEligibleIssueIds } from '../hooks/useRollResources'
import { useSnooze } from '../hooks/useSnooze'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import { refreshRollPoolAfterResult } from '../query/rollOfferCacheEffects'
import { readRollSnoozes, writeRollSnoozes } from '../services/api-roll'
import type { RollApi } from '../services/apiTypes'
import type { DieStateResponse, EligibleIssueIdsResponse, RollResourcesApi } from '../services/rollResourcesApi'
import type { RollResponse, RollWriteThrough } from '../types'

/*
 * #7513: snooze and unsnooze return the die state and pool they committed.
 * The cache takes them from the reply, so no die-state or eligible-pool GET
 * follows a successful write. A reply that cannot be used falls back to the
 * old reads.
 */

function dieState(die: number): DieStateResponse {
  return { die, ladder: [4, 6, 8, 10, 12, 20], default_die: 6, last_roll: null }
}

function pool(die: number, version: number, issueIds: number[]): EligibleIssueIdsResponse {
  return {
    die, issue_ids: issueIds, thread_ids: issueIds.map(id => id + 100), pool_reason: 'ready',
    graph_status: 'ok', pool_version: version,
    face_plan: { comic_count: issueIds.length, die, faces: [], requires_roll: true, resolving_faces: [] },
  }
}

const reads = { dieState: 0, eligible: 0 }

const resourcesApi: Pick<RollResourcesApi, 'dieState' | 'eligibleIssueIds'> = {
  dieState: () => {
    reads.dieState += 1
    return Promise.resolve(dieState(6))
  },
  eligibleIssueIds: () => {
    reads.eligible += 1
    return Promise.resolve(pool(6, 1, [1, 2, 3]))
  },
}

function wrapper({ children }: { children: ReactNode }) {
  return <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
}

/** Mount the two Roll reads the way the Roll page does, and wait for them. */
async function mountRollReads() {
  // SAFETY: the Roll reads under test call only dieState and eligibleIssueIds.
  const api = resourcesApi as RollResourcesApi
  const view = renderHook(() => ({ die: useRollDieState(api), pool: useRollEligibleIssueIds(api) }), { wrapper })
  await waitFor(() => expect(view.result.current.pool.data?.pool_version).toBe(1))
  await waitFor(() => expect(view.result.current.die.data?.die).toBe(6))
  reads.dieState = 0
  reads.eligible = 0
  return view
}

/** Let any read that a write started run to the end. */
async function settle() {
  await act(async () => { await Promise.resolve() })
  await waitFor(() => expect(queryClient.isFetching()).toBe(0))
}

const snoozedReply: RollWriteThrough = {
  die_state: dieState(8),
  eligible_issue_ids: pool(8, 2, [2, 3]),
  pool_version: 2,
  snoozed_thread_ids: [101],
}

function snoozeApi(writeThrough: RollWriteThrough) {
  return {
    rate: vi.fn(),
    snooze: vi.fn(async () => {
      // The offer client writes the passed series to the cookie (#6029).
      writeRollSnoozes([...readRollSnoozes(), 101])
      return { current_die: 8, pending_thread_id: 102, reading_mode_suggested: false, correction: null, write_through: writeThrough }
    }),
  }
}

function unsnoozeApi(writeThrough: RollWriteThrough): RollApi {
  return {
    roll: vi.fn(),
    reroll: vi.fn(),
    setDie: vi.fn(),
    reset: vi.fn(),
    unsnooze: vi.fn(async (threadId: number) => {
      writeRollSnoozes(readRollSnoozes().filter(id => id !== threadId))
      return { ...offer(6), restored: true, ...writeThrough }
    }),
  }
}

function offer(die: number): RollResponse {
  // SAFETY: the unsnooze path reads only these fields of the offer reply.
  return {
    thread_id: 102, title: 'Saga', issues_remaining: 3, queue_position: 1, total_issues: 5,
    issue_id: 2, issue_number: '2', next_issue_id: 2, next_issue_number: '2',
    die_size: die, result: 1, offset: 0, snoozed_count: 0,
    face_landings: [1], resolving_face: 1, direct_face: 1,
  } as RollResponse
}

beforeEach(() => {
  queryClient.clear()
  writeRollSnoozes([])
  reads.dieState = 0
  reads.eligible = 0
})

describe('snooze write-through (#7513)', () => {
  it('a successful snooze starts no die-state or pool read', async () => {
    await mountRollReads()
    const snooze = renderHook(() => useSnooze({ protectedApi: snoozeApi(snoozedReply) }), { wrapper })

    let outcome: Awaited<ReturnType<typeof snooze.result.current.mutate>> | undefined
    await act(async () => { outcome = await snooze.result.current.mutate(101) })
    await settle()

    expect(outcome?.refreshed).toBe(true)
    expect(reads).toEqual({ dieState: 0, eligible: 0 })
    expect(queryClient.getQueryData(queryKeys.roll.dieState())).toEqual(dieState(8))
    expect(queryClient.getQueryData(queryKeys.roll.eligibleIssueIdsAll())).toEqual(pool(8, 2, [2, 3]))
  })

  it('a successful unsnooze starts no die-state or pool read', async () => {
    writeRollSnoozes([101])
    await mountRollReads()
    const restored: RollWriteThrough = {
      die_state: dieState(6), eligible_issue_ids: pool(6, 3, [1, 2, 3]), pool_version: 3, snoozed_thread_ids: [],
    }
    const unsnooze = renderHook(() => useUnsnooze(unsnoozeApi(restored)), { wrapper })

    await act(async () => { await unsnooze.result.current.mutate(101) })
    await settle()

    expect(reads).toEqual({ dieState: 0, eligible: 0 })
    expect(queryClient.getQueryData(queryKeys.roll.eligibleIssueIdsAll())).toEqual(pool(6, 3, [1, 2, 3]))
  })

  it('a snoozing Roll Again needs no pool read after the result shows', async () => {
    await mountRollReads()
    const api: RollApi = {
      ...unsnoozeApi({}),
      reroll: vi.fn(async () => {
        writeRollSnoozes([...readRollSnoozes(), 101])
        return { ...offer(8), snoozed_thread_id: 101, ...snoozedReply }
      }),
    }
    const reroll = renderHook(() => useReroll(api), { wrapper })

    await act(async () => { await reroll.result.current.mutate(101) })
    act(() => refreshRollPoolAfterResult(queryClient))
    await settle()

    expect(reads).toEqual({ dieState: 0, eligible: 0 })
    expect(queryClient.getQueryData<DieStateResponse>(queryKeys.roll.dieState())?.die).toBe(8)
  })

  it('a reply without the changed resources falls back to the reads', async () => {
    await mountRollReads()
    const snooze = renderHook(() => useSnooze({ protectedApi: snoozeApi({}) }), { wrapper })

    await act(async () => { await snooze.result.current.mutate(101) })
    await settle()

    expect(reads.dieState).toBe(1)
    expect(reads.eligible).toBe(1)
  })

  it('a reply built from another snooze list falls back to the reads', async () => {
    writeRollSnoozes([101])
    await mountRollReads()
    const stale: RollWriteThrough = {
      die_state: dieState(6), eligible_issue_ids: pool(6, 3, [1, 2, 3]), pool_version: 3, snoozed_thread_ids: [55],
    }
    const unsnooze = renderHook(() => useUnsnooze(unsnoozeApi(stale)), { wrapper })

    await act(async () => { await unsnooze.result.current.mutate(101) })
    await settle()

    expect(reads.dieState).toBe(1)
    expect(reads.eligible).toBe(1)
  })

  it('a reply older than the cached pool falls back to the reads', async () => {
    await mountRollReads()
    queryClient.setQueryData(queryKeys.roll.eligibleIssueIdsAll(), pool(6, 9, [1, 2, 3]))
    const snooze = renderHook(() => useSnooze({ protectedApi: snoozeApi(snoozedReply) }), { wrapper })

    await act(async () => { await snooze.result.current.mutate(101) })
    await settle()

    expect(reads.eligible).toBe(1)
  })
})
