import { act, renderHook } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import {
  clearAllRollPendingSelections,
  clearRollPendingSelection,
  parseRollPendingSelection,
  readRollPendingSelection,
  rollPendingSelectionStorageKey,
  seedRollPendingSelectionFromOffer,
  useRollPendingSelection,
} from '../state/rollPendingSelection'

const USER = 7
const OTHER_USER = 9

function offer(threadId: number, issueId: number) {
  return {
    thread_id: threadId,
    title: 'Saga',
    issue_id: issueId,
    issue_number: '12',
    result: 3,
    issues_remaining: 5,
    queue_position: 2,
    total_issues: 54,
    reading_progress: '90%',
  }
}

beforeEach(() => {
  clearAllRollPendingSelections()
  localStorage.clear()
})

afterEach(() => {
  clearAllRollPendingSelections()
  localStorage.clear()
})

describe('browser-owned Roll pending selection (#6493)', () => {
  it('seeds from the roll offer and restores the same pending issue after a reload', () => {
    seedRollPendingSelectionFromOffer(USER, offer(42, 1001))

    // A "reload" is a fresh read of the same storage bucket.
    const restored = readRollPendingSelection(USER)
    expect(restored).toMatchObject({
      threadId: 42,
      issueId: 1001,
      title: 'Saga',
      issueNumber: '12',
      result: 3,
    })
  })

  it('is visible to a second tab through the storage event', () => {
    const { result } = renderHook(() => useRollPendingSelection(USER))
    expect(result.current).toBeNull()

    act(() => {
      // Another tab writes the shared localStorage bucket; the browser then
      // delivers a `storage` event to this tab.
      localStorage.setItem(
        rollPendingSelectionStorageKey(USER),
        JSON.stringify({ threadId: 42, issueId: 1001, title: 'Saga' }),
      )
      window.dispatchEvent(new StorageEvent('storage', {
        key: rollPendingSelectionStorageKey(USER),
      }))
    })

    expect(result.current?.threadId).toBe(42)
    expect(result.current?.issueId).toBe(1001)
  })

  it('keeps the selection when a rating of an unrelated issue succeeds', () => {
    seedRollPendingSelectionFromOffer(USER, offer(42, 1001))

    const cleared = clearRollPendingSelection(USER, { threadId: 77, issueId: 2002 })

    expect(cleared).toBe(false)
    expect(readRollPendingSelection(USER)?.issueId).toBe(1001)
  })

  it('clears only on a successful read/rating of that exact issue', () => {
    seedRollPendingSelectionFromOffer(USER, offer(42, 1001))

    // Same thread, different issue: not the offered issue, so it stays.
    expect(clearRollPendingSelection(USER, { threadId: 42, issueId: 9999 })).toBe(false)
    expect(readRollPendingSelection(USER)).not.toBeNull()

    expect(clearRollPendingSelection(USER, { threadId: 42, issueId: 1001 })).toBe(true)
    expect(readRollPendingSelection(USER)).toBeNull()
  })

  it('a failed request keeps the selection (no clear is issued on failure)', () => {
    seedRollPendingSelectionFromOffer(USER, offer(42, 1001))
    // Failure path: callers only clear after a confirmed success, so the
    // selection must still be intact when no clear happens.
    expect(readRollPendingSelection(USER)?.threadId).toBe(42)
  })

  it('Reset clears the selection unconditionally', () => {
    seedRollPendingSelectionFromOffer(USER, offer(42, 1001))

    expect(clearRollPendingSelection(USER)).toBe(true)
    expect(readRollPendingSelection(USER)).toBeNull()
  })

  it('an account switch does not leak one reader\'s selection to another', () => {
    seedRollPendingSelectionFromOffer(USER, offer(42, 1001))

    expect(readRollPendingSelection(OTHER_USER)).toBeNull()
    expect(readRollPendingSelection(USER)?.threadId).toBe(42)

    const { result, rerender } = renderHook(
      ({ userId }: { userId: number }) => useRollPendingSelection(userId),
      { initialProps: { userId: USER } },
    )
    expect(result.current?.threadId).toBe(42)

    rerender({ userId: OTHER_USER })
    expect(result.current).toBeNull()

    // Signing out (unknown user) also reads nothing.
    expect(readRollPendingSelection(null)).toBeNull()
  })

  it('never seeds a selection for an empty-pool offer', () => {
    expect(seedRollPendingSelectionFromOffer(USER, { thread_id: null })).toBeNull()
    expect(readRollPendingSelection(USER)).toBeNull()
  })

  it('rejects malformed stored payloads', () => {
    expect(parseRollPendingSelection('not json')).toBeNull()
    expect(parseRollPendingSelection(JSON.stringify({ threadId: 'x' }))).toBeNull()
    expect(parseRollPendingSelection(JSON.stringify({ threadId: -1 }))).toBeNull()
    expect(parseRollPendingSelection(null)).toBeNull()
  })

  it('a newer offer supersedes the previous selection and stale clears cannot erase it', () => {
    seedRollPendingSelectionFromOffer(USER, offer(42, 1001))
    seedRollPendingSelectionFromOffer(USER, offer(55, 3003))

    expect(clearRollPendingSelection(USER, { threadId: 42, issueId: 1001 })).toBe(false)
    expect(readRollPendingSelection(USER)).toMatchObject({ threadId: 55, issueId: 3003 })
  })
})
