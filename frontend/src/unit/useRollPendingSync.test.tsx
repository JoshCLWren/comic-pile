import { vi } from 'vitest'
import { act, renderHook } from '@testing-library/react'
import { useRollPendingSync } from '../pages/QueuePage/useRollPendingSync'
import {
  readRollPendingSelection,
  writeRollPendingSelection,
} from '../state/rollPendingSelection'
import type { RollBootstrapResponse } from '../types/rollBootstrap'

const USER_ID = 42

function bootstrap(overrides: Partial<RollBootstrapResponse> = {}): RollBootstrapResponse {
  return {
    session_id: 1,
    user_id: 1,
    pending_thread_id: null,
    last_rolled_result: 3,
    // SAFETY: the mode payload is not read by the pending sync
    session_mode: 'manual' as never,
    active_thread: null,
    roll_pool: [],
    snoozed_threads: [],
    snoozed_count: 0,
    ...overrides,
  }
}

beforeEach(() => {
  localStorage.clear()
})

describe('useRollPendingSync', () => {
  it('has no Roll state until the bootstrap resolves', () => {
    const { result: absent } = renderHook(() =>
      useRollPendingSync({ rollBootstrap: null, userId: USER_ID, refetchQueue: vi.fn() }),
    )
    const { result: undef } = renderHook(() =>
      useRollPendingSync({ rollBootstrap: undefined, userId: USER_ID, refetchQueue: vi.fn() }),
    )

    expect(absent.current.rollState).toBeUndefined()
    expect(undef.current.rollState).toBeUndefined()
  })

  it('derives the complete snoozed id list from the Roll bootstrap', () => {
    const { result } = renderHook(() =>
      useRollPendingSync({
        rollBootstrap: bootstrap({ snoozed_threads: [{ id: 5, title: 'Saga' }] }),
        userId: USER_ID,
        refetchQueue: vi.fn(),
      }),
    )

    expect(result.current.rollState?.snoozed_thread_ids).toEqual([5])
  })

  it('reads the pending thread from the browser-owned store, not Bootstrap', () => {
    writeRollPendingSelection(USER_ID, { threadId: 7, title: 'Saga' })

    const { result } = renderHook(() =>
      useRollPendingSync({
        // Bootstrap names no pending thread; the store names 7 — the store wins.
        rollBootstrap: bootstrap(),
        userId: USER_ID,
        refetchQueue: vi.fn(),
      }),
    )

    expect(result.current.rollState?.pendingThreadId).toBe(7)
  })

  it('reports null pending when the browser store is empty', () => {
    const { result } = renderHook(() =>
      useRollPendingSync({
        rollBootstrap: bootstrap(),
        userId: USER_ID,
        refetchQueue: vi.fn(),
      }),
    )

    expect(result.current.rollState?.pendingThreadId).toBeNull()
  })

  it('uses the complete snoozed id list rather than the 20-row display summary', () => {
    const displayed = Array.from({ length: 20 }, (_, index) => ({
      id: index + 1,
      title: `Series ${index + 1}`,
    }))
    const allIds = Array.from({ length: 25 }, (_, index) => index + 1)
    const { result } = renderHook(() =>
      useRollPendingSync({
        rollBootstrap: bootstrap({ snoozed_threads: displayed, snoozed_thread_ids: allIds, snoozed_count: 25 }),
        userId: USER_ID,
        refetchQueue: vi.fn(),
      }),
    )

    expect(result.current.rollState?.snoozed_thread_ids).toEqual(allIds)
  })

  it('derives the partition key from the Bootstrap user when no explicit key is passed', () => {
    writeRollPendingSelection(1, { threadId: 7, title: 'Saga' })

    const { result } = renderHook(() =>
      useRollPendingSync({ rollBootstrap: bootstrap(), refetchQueue: vi.fn() }),
    )

    expect(result.current.userId).toBe(1)
    expect(result.current.rollState?.pendingThreadId).toBe(7)
  })

  it('clears the browser-owned selection only for the saved issue', () => {
    writeRollPendingSelection(USER_ID, { threadId: 7, issueId: 9, title: 'Saga' })

    const { result } = renderHook(() =>
      useRollPendingSync({ rollBootstrap: bootstrap(), userId: USER_ID, refetchQueue: vi.fn() }),
    )

    act(() => result.current.clearPendingForIssue(10))
    expect(readRollPendingSelection(USER_ID)).not.toBeNull()
    act(() => result.current.clearPendingForIssue(9))
    expect(readRollPendingSelection(USER_ID)).toBeNull()
  })

  it('refetches the queue on update without any session call', async () => {
    const refetchQueue = vi.fn().mockResolvedValue(undefined)
    const { result } = renderHook(() =>
      useRollPendingSync({ rollBootstrap: bootstrap(), userId: USER_ID, refetchQueue }),
    )

    await result.current.onUpdated()
    await result.current.onRefetchRollState()

    expect(refetchQueue).toHaveBeenCalledTimes(1)
  })
})
