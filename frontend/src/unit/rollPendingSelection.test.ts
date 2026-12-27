/**
 * #6493 — browser-owned Roll pending selection.
 *
 * The store replaces the server pending pointer on the Roll page: seeded
 * from the offer response, restored after a reload, synced across tabs,
 * partitioned by signed-in user id, and cleared only for the exact pending
 * issue/thread, a cancel, or an explicit Reset.
 */
import { act, renderHook, waitFor } from '../test/renderWithQueryClient'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  beginReadingOffer,
  clearRollPendingSelection,
  clearRollPendingSelectionForIssue,
  clearRollPendingSelectionForThread,
  clearRollPendingSelectionsOnSignIn,
  markRollPendingSelectionSeen,
  readRollPendingSelection,
  rollPendingSelectionStorageKey,
  useRollPendingSelection,
  useRollPendingSelectionController,
  writeRollPendingSelection,
  writeRollPendingSelectionFromOffer,
} from '../state/rollPendingSelection'
import { useRollPendingSession } from '../pages/RollPage/useRollPendingSession'
import { useRollPageState } from '../pages/RollPage/useRollPageState'
import type { RollResponse } from '../types'

const USER_ID = 42

function offerResponse(overrides: Partial<RollResponse> = {}): RollResponse {
  return {
    thread_id: 7,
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

beforeEach(() => {
  localStorage.clear()
  vi.clearAllMocks()
})

describe('roll pending selection store (#6493)', () => {
  it('seeds from the offer response and restores the same issue after a reload', () => {
    const seeded = writeRollPendingSelectionFromOffer(USER_ID, offerResponse())
    expect(seeded).toMatchObject({ threadId: 7, issueId: 700, title: 'Saga', result: 4, dieSize: 6 })

    // A reload is a fresh read of the same partitioned storage record.
    const restored = readRollPendingSelection(USER_ID)
    expect(restored).toMatchObject({
      threadId: 7,
      issueId: 700,
      title: 'Saga',
      result: 4,
      dieSize: 6,
      totalIssues: 12,
      nextIssueId: 701,
    })
    expect(localStorage.getItem(rollPendingSelectionStorageKey(USER_ID))).toContain('"threadId":7')
  })

  it('keeps Read it on the exact offered issue across return, without consuming another offer', () => {
    writeRollPendingSelectionFromOffer(USER_ID, offerResponse())
    expect(readRollPendingSelection(USER_ID)?.reading).toBe(false)
    expect(beginReadingOffer(USER_ID, 7, 700)).toBe(true)
    expect(readRollPendingSelection(USER_ID)).toMatchObject({ issueId: 700, reading: true })
    writeRollPendingSelectionFromOffer(USER_ID, offerResponse({ issue_id: 701 }))
    expect(beginReadingOffer(USER_ID, 7, 700)).toBe(false)
    expect(readRollPendingSelection(USER_ID)).toMatchObject({ issueId: 701, reading: false })
  })

  it('restores the pending rating view on a fresh mount (reload) once its landing was seen', async () => {
    writeRollPendingSelectionFromOffer(USER_ID, offerResponse())
    const unseen = renderHook(() => {
      const state = useRollPageState()
      useRollPendingSession({ state, pendingSelection: useRollPendingSelection(USER_ID), rollPool: [] })
      return state
    })
    // The die shows it first (#7932).
    expect(unseen.result.current.isRatingView).toBe(false)
    unseen.unmount()
    markRollPendingSelectionSeen(USER_ID)

    const first = renderHook(() => {
      const state = useRollPageState()
      useRollPendingSession({ state, pendingSelection: useRollPendingSelection(USER_ID), rollPool: [] })
      return state
    })
    await waitFor(() => expect(first.result.current.isRatingView).toBe(true))
    expect(first.result.current.activeRatingThread).toMatchObject({ id: 7, title: 'Saga', issue_id: 700 })
    // A restored rating starts at the prediction floor, never empty (#7751).
    expect(first.result.current.rating).toBe(3.5)
    first.unmount()

    // Remounting with the same storage is the reload path: same pending issue.
    const second = renderHook(() => {
      const state = useRollPageState()
      useRollPendingSession({ state, pendingSelection: useRollPendingSelection(USER_ID), rollPool: [] })
      return state
    })
    await waitFor(() => expect(second.result.current.isRatingView).toBe(true))
    expect(second.result.current.selectedThreadId).toBe(7)
    expect(second.result.current.activeRatingThread?.issue_id).toBe(700)
    expect(second.result.current.rolledResult).toBe(4)
    second.unmount()
  })

  it('a second tab sees the selection through the storage event', async () => {
    // Tab B starts empty, then tab A seeds the selection.
    const tabB = renderHook(() => useRollPendingSelection(USER_ID))
    expect(tabB.result.current).toBeNull()

    act(() => {
      writeRollPendingSelectionFromOffer(USER_ID, offerResponse())
    })

    // The writing tab updates through the same-tab event; dispatching the
    // cross-tab storage event proves the other-tab listener path as well.
    await waitFor(() => expect(tabB.result.current?.threadId).toBe(7))
    act(() => {
      clearRollPendingSelection(USER_ID)
      window.dispatchEvent(new StorageEvent('storage', { key: rollPendingSelectionStorageKey(USER_ID) }))
    })
    await waitFor(() => expect(tabB.result.current).toBeNull())
    tabB.unmount()
  })

  it('clearing for an unrelated direct-read issue keeps the pending selection', () => {
    writeRollPendingSelectionFromOffer(USER_ID, offerResponse())

    // A successful direct read of a different issue must not clear it.
    expect(clearRollPendingSelectionForIssue(USER_ID, 999)).toBe(false)
    expect(readRollPendingSelection(USER_ID)).toMatchObject({ threadId: 7, issueId: 700 })

    // A successful read/rating of the exact pending issue clears it.
    expect(clearRollPendingSelectionForIssue(USER_ID, 700)).toBe(true)
    expect(readRollPendingSelection(USER_ID)).toBeNull()
  })

  it('clearing for a different thread keeps the selection; the pending thread clears it', () => {
    writeRollPendingSelectionFromOffer(USER_ID, offerResponse())

    expect(clearRollPendingSelectionForThread(USER_ID, 8)).toBe(false)
    expect(readRollPendingSelection(USER_ID)?.threadId).toBe(7)

    expect(clearRollPendingSelectionForThread(USER_ID, 7)).toBe(true)
    expect(readRollPendingSelection(USER_ID)).toBeNull()
  })

  it('Reset clears the selection unconditionally', () => {
    const { result } = renderHook(() => useRollPendingSelectionController(USER_ID))
    act(() => {
      result.current.seedFromOffer(offerResponse())
    })
    expect(result.current.selection?.threadId).toBe(7)

    act(() => {
      result.current.clear()
    })
    expect(result.current.selection).toBeNull()
    expect(readRollPendingSelection(USER_ID)).toBeNull()
  })

  it('partitions by user id: an account switch never leaks the selection', () => {
    writeRollPendingSelectionFromOffer(USER_ID, offerResponse())

    expect(readRollPendingSelection(99)).toBeNull()
    expect(readRollPendingSelection(null)).toBeNull()

    // The original reader's partition is intact when they return.
    expect(readRollPendingSelection(USER_ID)).toMatchObject({ threadId: 7, issueId: 700 })
  })

  it('switching the hook user id swaps partitions instead of carrying the selection over', async () => {
    writeRollPendingSelection(USER_ID, { threadId: 7, issueId: 700, title: 'Saga Owner A' })
    writeRollPendingSelection(99, { threadId: 9, issueId: 900, title: 'Saga Owner B' })

    const { result, rerender } = renderHook(
      ({ userId }: { userId: number }) => useRollPendingSelection(userId),
      { initialProps: { userId: USER_ID } },
    )
    expect(result.current).toMatchObject({ threadId: 7, title: 'Saga Owner A' })

    rerender({ userId: 99 })
    await waitFor(() => expect(result.current).toMatchObject({ threadId: 9, title: 'Saga Owner B' }))

    rerender({ userId: USER_ID })
    await waitFor(() => expect(result.current).toMatchObject({ threadId: 7, title: 'Saga Owner A' }))
  })

  it('ignores malformed or foreign records instead of restoring them', () => {
    localStorage.setItem(rollPendingSelectionStorageKey(USER_ID), 'not json')
    expect(readRollPendingSelection(USER_ID)).toBeNull()

    localStorage.setItem(
      rollPendingSelectionStorageKey(USER_ID),
      JSON.stringify({ userId: 'someone-else', threadId: 7, issueId: 700, title: 'Saga', issuesRemaining: 1, queuePosition: 1 }),
    )
    expect(readRollPendingSelection(USER_ID)).toBeNull()
  })

  it('refuses to seed an invalid offer (no thread id or title)', () => {
    expect(writeRollPendingSelection(USER_ID, { threadId: 0, title: 'Saga' })).toBeNull()
    expect(writeRollPendingSelection(USER_ID, { threadId: 7, title: '' })).toBeNull()
    expect(readRollPendingSelection(USER_ID)).toBeNull()
  })

  it('never stores the unsnooze no-result sentinel as a rolled face', () => {
    // The unsnooze response mirrors the offer shape with result 0: it restored
    // a pending roll, but no die produced a face. 0 is the manual-pick
    // tombstone, so persisting it would label the restore "Picked manually".
    const seeded = writeRollPendingSelectionFromOffer(USER_ID, offerResponse({ result: 0 }))
    expect(seeded?.result).toBeNull()
    expect(readRollPendingSelection(USER_ID)?.result).toBeNull()
  })

  it('reads a legacy zero-faced record as no roll result', () => {
    localStorage.setItem(
      rollPendingSelectionStorageKey(USER_ID),
      JSON.stringify({
        userId: String(USER_ID),
        threadId: 7,
        issueId: 700,
        title: 'Saga',
        result: 0,
        issuesRemaining: 1,
        queuePosition: 1,
        totalIssues: null,
        readingProgress: null,
        issueNumber: '4',
        issueNumberAlias: null,
        providerIssueNumber: null,
        nextIssueId: null,
        nextIssueNumber: null,
        explanation: null,
      }),
    )
    expect(readRollPendingSelection(USER_ID)?.result).toBeNull()
  })

  it('a sign-in discards every persisted pending selection', () => {
    writeRollPendingSelection(USER_ID, { threadId: 7, title: 'Saga Owner A' })
    writeRollPendingSelection(99, { threadId: 9, title: 'Saga Owner B' })

    clearRollPendingSelectionsOnSignIn()

    expect(readRollPendingSelection(USER_ID)).toBeNull()
    expect(readRollPendingSelection(99)).toBeNull()
    expect(localStorage.getItem(rollPendingSelectionStorageKey(USER_ID))).toBeNull()
    expect(localStorage.getItem(rollPendingSelectionStorageKey(99))).toBeNull()
  })

  it('a cancelled pick superseded by Roll Again never reopens after sign-in', async () => {
    // Roll the series that Roll Again will cancel.
    writeRollPendingSelectionFromOffer(USER_ID, offerResponse({ thread_id: 7, title: 'The Monarchy', issue_id: 700, result: 2 }))
    // Roll Again replaces it with the reroll.
    writeRollPendingSelectionFromOffer(USER_ID, offerResponse({ thread_id: 8, title: 'What If Vol 2', issue_id: 800, result: 4 }))
    // A stale unsnooze restore puts the cancelled series back with result 0.
    writeRollPendingSelectionFromOffer(USER_ID, offerResponse({ thread_id: 7, title: 'The Monarchy', issue_id: 700, result: 0 }))
    expect(readRollPendingSelection(USER_ID)?.threadId).toBe(7)

    // Signing in discards browser-owned Roll state; the server offer is the
    // only source of truth.
    clearRollPendingSelectionsOnSignIn()

    const { result } = renderHook(() => {
      const state = useRollPageState()
      useRollPendingSession({ state, pendingSelection: useRollPendingSelection(USER_ID), rollPool: [] })
      return state
    })
    await waitFor(() => expect(result.current.isRatingView).toBe(false))
    expect(result.current.activeRatingThread).toBeNull()
  })
})
