import { act, renderHook, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { useRollPendingSync } from '../pages/QueuePage/useRollPendingSync'
import type { RollBootstrapResponse } from '../types/rollBootstrap'
import {
  clearRollPendingSelection,
  rollPendingSelectionStorageKey,
  useRollPendingSelection,
  writeRollPendingSelectionFromOffer,
} from '../state/rollPendingSelection'
import { cast } from '../utils/cast'
import type { RollResponse } from '../types'

/**
 * #6494 — the Queue reads the browser-owned Roll pending selection.
 *
 * The pending series the Queue renders from is the selection a Roll offer wrote
 * into partitioned local storage (#6493), not the Bootstrap pending pointer.
 * Only the snoozed id list still comes from Bootstrap, because #6498 retires
 * that client.
 */
const USER_ID = 7

/**
 * The Queue reads only the Bootstrap-owned snoozed list (#6494), so this
 * fixture deliberately carries no Bootstrap pending pointer at all: the pending
 * series is browser-owned and each test seeds it from a Roll offer instead.
 */
function bootstrap(overrides: Partial<RollBootstrapResponse> = {}): RollBootstrapResponse {
  return cast<RollBootstrapResponse>({
    session_id: 1,
    user_id: USER_ID,
    snoozed_threads: [],
    snoozed_count: 0,
    ...overrides,
  })
}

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
  rollBootstrap: RollBootstrapResponse | null | undefined,
  refetchQueue: () => Promise<void> = vi.fn().mockResolvedValue(undefined),
) {
  return renderHook(() => useRollPendingSync({ rollBootstrap, refetchQueue, userId: USER_ID }))
}

beforeEach(() => {
  localStorage.clear()
})

describe('useRollPendingSync', () => {
  it('has no Roll state until the bootstrap resolves', () => {
    const { result: absent } = renderPendingSync(null)
    const { result: undef } = renderPendingSync(undefined)

    expect(absent.current.rollState).toBeUndefined()
    expect(undef.current.rollState).toBeUndefined()
  })

  it('derives the pending series from the browser-owned selection the Roll page seeded', () => {
    act(() => {
      writeRollPendingSelectionFromOffer(USER_ID, offerResponse())
    })

    const { result } = renderPendingSync(bootstrap({ snoozed_threads: [{ id: 5, title: 'Descender' }] }))

    expect(result.current.rollState?.pendingThreadId).toBe(9)
    expect(result.current.rollState?.snoozed_thread_ids).toEqual([5])
  })

  it('uses the complete snoozed id list rather than the 20-row display summary', () => {
    const displayed = Array.from({ length: 20 }, (_, index) => ({
      id: index + 1,
      title: `Series ${index + 1}`,
    }))
    const allIds = Array.from({ length: 25 }, (_, index) => index + 1)
    const { result } = renderPendingSync(
      bootstrap({ snoozed_threads: displayed, snoozed_thread_ids: allIds, snoozed_count: 25 }),
    )

    expect(result.current.rollState?.snoozed_thread_ids).toEqual(allIds)
  })

  it('treats an empty browser selection as authoritative (post-rate scenario)', () => {
    const { result } = renderPendingSync(bootstrap())

    expect(result.current.rollState?.pendingThreadId).toBeNull()
  })

  it('shows the pending series a second tab selected, through the storage event', async () => {
    const { result } = renderPendingSync(bootstrap())
    expect(result.current.rollState?.pendingThreadId).toBeNull()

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
    await waitFor(() => expect(result.current.rollState?.pendingThreadId).toBe(9))

    // Rating that issue from either tab clears the store; the other tab follows.
    act(() => {
      clearRollPendingSelection(USER_ID)
      window.dispatchEvent(
        new StorageEvent('storage', { key: rollPendingSelectionStorageKey(USER_ID) }),
      )
    })
    await waitFor(() => expect(result.current.rollState?.pendingThreadId).toBeNull())
  })

  it('resolves the signed-in user partition from AuthContext when no override is given', () => {
    // No `userId` override: the hook falls back to AuthContext, which is absent
    // in this hook test, so the anonymous partition holds nothing.
    const { result } = renderHook(() =>
      useRollPendingSync({ rollBootstrap: bootstrap(), refetchQueue: vi.fn() }),
    )
    const { result: anonymousRead } = renderHook(() => useRollPendingSelection(null))

    expect(anonymousRead.current).toBeNull()
    expect(result.current.pendingUserId).toBeNull()
  })

  it('refetches the queue on update without any session call', async () => {
    const refetchQueue = vi.fn().mockResolvedValue(undefined)
    const { result } = renderPendingSync(bootstrap(), refetchQueue)

    await result.current.onUpdated()
    await result.current.onRefetchRollState()

    expect(refetchQueue).toHaveBeenCalledTimes(1)
  })
})