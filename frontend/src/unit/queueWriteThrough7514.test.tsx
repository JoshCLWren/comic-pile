import { type ReactNode } from 'react'
import { QueryClientProvider, useInfiniteQuery } from '@tanstack/react-query'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { act, renderHook, waitFor } from '../test/renderWithQueryClient'
import { queueThreadsQueryOptions, useMoveToFront, useShuffleQueue, type QueueApi } from '../hooks/useQueue'
import { useRollDieState, useRollEligibleIssueIds } from '../hooks/useRollResources'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import type { QueueWriteThrough } from '../query/queueWriteThroughCacheEffects'
import { writeRollSnoozes } from '../services/api-roll'
import type { DieStateResponse, EligibleIssueIdsResponse, RollResourcesApi } from '../services/rollResourcesApi'
import type { ThreadListItem, ThreadListResponse } from '../types'

/*
 * #7514: a Queue move or shuffle returns the Roll pool and the first Queue
 * page it committed. The cache takes them from the reply, so no die-state,
 * eligible-pool or Queue page GET follows a successful write. A reply that
 * cannot be used falls back to the old reads.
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

function queuePage(ids: number[]): ThreadListResponse {
  // SAFETY: the Queue list under test reads only the thread ids.
  const threads = ids.map(id => ({ id }) as ThreadListItem)
  return { threads, next_page_token: null, active_count: ids.length }
}

const reads = { dieState: 0, eligible: 0, queue: 0 }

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

const threadsList = {
  list: () => {
    reads.queue += 1
    return Promise.resolve(queuePage([101, 102, 103]))
  },
}

function wrapper({ children }: { children: ReactNode }) {
  return <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
}

/** Mount the Roll reads and the default Queue list, and wait for them. */
async function mountReads() {
  // SAFETY: the Roll reads under test call only dieState and eligibleIssueIds.
  const api = resourcesApi as RollResourcesApi
  const view = renderHook(() => ({
    die: useRollDieState(api),
    pool: useRollEligibleIssueIds(api),
    queue: useInfiniteQuery({ ...queueThreadsQueryOptions(undefined, 'position', threadsList), refetchOnWindowFocus: true }),
  }), { wrapper })
  await waitFor(() => expect(view.result.current.pool.data?.pool_version).toBe(1))
  await waitFor(() => expect(view.result.current.die.data?.die).toBe(6))
  await waitFor(() => expect(view.result.current.queue.data?.pages).toHaveLength(1))
  reads.dieState = 0
  reads.eligible = 0
  reads.queue = 0
  return view
}

async function settle() {
  await act(async () => { await Promise.resolve() })
  await waitFor(() => expect(queryClient.isFetching()).toBe(0))
}

const movedReply: QueueWriteThrough = {
  die_state: dieState(6),
  eligible_issue_ids: pool(6, 2, [3, 1, 2]),
  pool_version: 2,
  snoozed_thread_ids: [],
  queue_page: queuePage([103, 101, 102]),
}

function queueApi(reply: QueueWriteThrough | void): QueueApi {
  return {
    moveToPosition: vi.fn(async () => reply),
    moveToFront: vi.fn(async () => reply),
    moveToBack: vi.fn(async () => reply),
    shuffle: vi.fn(async () => reply),
  }
}

function defaultList() {
  return queryClient.getQueryData<{ pages: ThreadListResponse[] }>(queueThreadsQueryOptions().queryKey)
}

beforeEach(() => {
  queryClient.clear()
  writeRollSnoozes([])
  reads.dieState = 0
  reads.eligible = 0
  reads.queue = 0
})

describe('Queue write-through (#7514)', () => {
  it('a successful move starts no Roll or Queue read', async () => {
    const view = await mountReads()
    const move = renderHook(() => useMoveToFront({ api: queueApi(movedReply) }), { wrapper })

    await act(async () => { await move.result.current.mutate(103) })
    await settle()

    expect(reads).toEqual({ dieState: 0, eligible: 0, queue: 0 })
    expect(view.result.current.queue.data?.pages[0].threads.map(row => row.id)).toEqual([103, 101, 102])
    expect(queryClient.getQueryData(queryKeys.roll.eligibleIssueIdsAll())).toEqual(pool(6, 2, [3, 1, 2]))
  })

  it('a successful shuffle starts no Roll or Queue read', async () => {
    await mountReads()
    const shuffle = renderHook(() => useShuffleQueue({ api: queueApi(movedReply) }), { wrapper })

    await act(async () => { await shuffle.result.current.mutate() })
    await settle()

    expect(reads).toEqual({ dieState: 0, eligible: 0, queue: 0 })
    expect(defaultList()?.pages[0].threads.map(row => row.id)).toEqual([103, 101, 102])
  })

  it('a reply without the Queue page falls back to the reads', async () => {
    await mountReads()
    const partial: QueueWriteThrough = { ...movedReply, queue_page: null }
    const move = renderHook(() => useMoveToFront({ api: queueApi(partial) }), { wrapper })

    await act(async () => { await move.result.current.mutate(103) })
    await settle()

    expect(reads).toEqual({ dieState: 1, eligible: 1, queue: 1 })
  })

  it('a reply built from another snooze list falls back to the reads', async () => {
    writeRollSnoozes([101])
    await mountReads()
    const move = renderHook(() => useMoveToFront({ api: queueApi(movedReply) }), { wrapper })

    await act(async () => { await move.result.current.mutate(103) })
    await settle()

    expect(reads).toEqual({ dieState: 1, eligible: 1, queue: 1 })
  })

  it('a write with no reply falls back to the reads', async () => {
    await mountReads()
    const move = renderHook(() => useMoveToFront({ api: queueApi(undefined) }), { wrapper })

    await act(async () => { await move.result.current.mutate(103) })
    await settle()

    expect(reads).toEqual({ dieState: 1, eligible: 1, queue: 1 })
  })
})
