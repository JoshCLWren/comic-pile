import { act, renderHook, waitFor } from '../test/renderWithQueryClient'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { useRollPendingSync } from '../pages/QueuePage/useRollPendingSync'
import {
  clearRollPendingSelection,
  rollPendingSelectionStorageKey,
  writeRollPendingSelectionFromOffer,
} from '../state/rollPendingSelection'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import type { RollResponse } from '../types'

/**
 * #6494/#6498 — the Queue reads the browser-owned Roll pending selection and
 * the browser-owned snooze cookie. No server bootstrap is involved.
 */
const USER_ID = 7

/** One `POST /v2/roll/offer` response, exactly as the Roll page seeds from it. */
function offerResponse(overrides: Partial<RollResponse> = {}): RollResponse {
  return {
    thread_id: 9,
    title: 'Saga',
    issues_remaining: 3,
    queue_position: 2,
    die_size: 6,
    result: 4,
    offset: 0,
    snoozed_count: 0,
    issue_id: 700,
    issue_number: '4',
    next_issue_id: 701,
    next_issue_number: '5',
    total_issues: 12,
    reading_progress: '25.0%',
    ...overrides,
  }
}

function renderPendingSync(
  snoozedThreadIds: readonly number[] = [],
  refetchQueue: () => Promise<void> = vi.fn().mockResolvedValue(undefined),
) {
  return renderHook(() => useRollPendingSync({ snoozedThreadIds, refetchQueue, userId: USER_ID }))
}

beforeEach(() => {
  localStorage.clear()
  vi.restoreAllMocks()
})

describe('useRollPendingSync', () => {
  it('derives the pending series from the browser-owned selection the Roll page seeded', () => {
    act(() => {
      writeRollPendingSelectionFromOffer(USER_ID, offerResponse())
    })

    const { result } = renderPendingSync([5])

    expect(result.current.rollState.pendingThreadId).toBe(9)
    expect(result.current.rollState.snoozed_thread_ids).toEqual([5])
  })

  it('uses the complete snoozed id list it is given', () => {
    const allIds = Array.from({ length: 25 }, (_, index) => index + 1)
    const { result } = renderPendingSync(allIds)

    expect(result.current.rollState.snoozed_thread_ids).toEqual(allIds)
  })

  it('treats an empty browser selection as authoritative (post-rate scenario)', () => {
    const { result } = renderPendingSync()

    expect(result.current.rollState.pendingThreadId).toBeNull()
  })

  it('shows the pending series a second tab selected, through the storage event', async () => {
    const { result } = renderPendingSync()
    expect(result.current.rollState.pendingThreadId).toBeNull()

    // Tab A (the Roll page) writes the selection; tab B hears the storage event.
    act(() => {
      writeRollPendingSelectionFromOffer(USER_ID, offerResponse())
      window.dispatchEvent(
        new StorageEvent('storage', {
          key: rollPendingSelectionStorageKey(USER_ID),
          newValue: JSON.stringify({ threadId: 9 }),
        }),
      )
    })
    await waitFor(() => expect(result.current.rollState.pendingThreadId).toBe(9))

    // Rating that issue from either tab clears the store; the other tab follows.
    act(() => {
      clearRollPendingSelection(USER_ID)
      window.dispatchEvent(
        new StorageEvent('storage', { key: rollPendingSelectionStorageKey(USER_ID) }),
      )
    })
    await waitFor(() => expect(result.current.rollState.pendingThreadId).toBeNull())
  })

  it('refetches the queue on update and the scoped pool on roll-state refresh', async () => {
    const refetchQueue = vi.fn().mockResolvedValue(undefined)
    const invalidateQueries = vi.spyOn(queryClient, 'invalidateQueries').mockResolvedValue()
    const { result } = renderPendingSync([], refetchQueue)

    await result.current.onUpdated()
    await result.current.onRefetchRollState()

    expect(refetchQueue).toHaveBeenCalledTimes(1)
    expect(invalidateQueries).toHaveBeenCalledWith(
      { queryKey: queryKeys.roll.eligibleIssueIdsAll() },
      { throwOnError: true },
    )
  })
})
