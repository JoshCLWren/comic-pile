import { vi } from 'vitest'
import { act, renderHook } from '@testing-library/react'
import { useRollPendingSync } from '../pages/QueuePage/useRollPendingSync'
import { writeRollPendingSelection, rollPendingSelectionStorageKey } from '../state/rollPendingSelection'
import type { RollBootstrapResponse, SessionMode } from '../types/rollBootstrap'

const USER_ID = 42

/** Legacy-default reading-mode snapshot; the pending sync never reads its fields. */
const SESSION_MODE: SessionMode = {
  active_bandwidth: null,
  predicted_bandwidth: null,
  bandwidth_confidence: null,
  bandwidth_source: null,
  bandwidth_version: null,
  active_intent: null,
  predicted_intent: null,
  intent_confidence: null,
  intent_source: null,
  intent_version: null,
  session_mode_correction_guidance: null,
}

function bootstrap(overrides: Partial<RollBootstrapResponse> = {}): RollBootstrapResponse {
  // SAFETY: the fixture intentionally omits the server's pending-pointer field
  // and other data the pending sync never reads, because the browser-owned
  // pending store (#6493) replaced it; the assertions prove the store wins.
  return {
    session_id: 1,
    user_id: 1,
    last_rolled_result: 3,
    session_mode: SESSION_MODE,
    active_thread: null,
    roll_pool: [],
    snoozed_threads: [],
    snoozed_count: 0,
    ...overrides,
  } as RollBootstrapResponse
}

beforeEach(() => {
  localStorage.clear()
})

describe('useRollPendingSync', () => {
  it('derives pending thread from the store even when bootstrap is null/undefined', () => {
    const { result: absent } = renderHook(() =>
      useRollPendingSync({ rollBootstrap: null, userId: USER_ID, refetchQueue: vi.fn() }),
    )
    const { result: undef } = renderHook(() =>
      useRollPendingSync({ rollBootstrap: undefined, userId: USER_ID, refetchQueue: vi.fn() }),
    )

    // When bootstrap is null/undefined (loading or failed), a minimal rollState is
    // derived from the browser-owned pending store so pending-aware UI (snooze gating,
    // pending card) survives a bootstrap outage.
    expect(absent.current.rollState).toEqual({ pendingThreadId: null, snoozed_thread_ids: [] })
    expect(undef.current.rollState).toEqual({ pendingThreadId: null, snoozed_thread_ids: [] })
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

  it('follows a pending selection written by another tab', () => {
    const { result } = renderHook(() =>
      useRollPendingSync({
        rollBootstrap: bootstrap(),
        userId: USER_ID,
        refetchQueue: vi.fn(),
      }),
    )

    act(() => {
      // Another tab writes storage directly; this tab only sees the storage event.
      localStorage.setItem(
        rollPendingSelectionStorageKey(USER_ID),
        JSON.stringify({
          userId: String(USER_ID), threadId: 9, issueId: null, title: 'Descender', result: null,
          issuesRemaining: 1, queuePosition: 2, totalIssues: null, readingProgress: null,
          issueNumber: null, issueNumberAlias: null, providerIssueNumber: null,
          nextIssueId: null, nextIssueNumber: null, explanation: null,
        }),
      )
      window.dispatchEvent(new StorageEvent('storage', { key: rollPendingSelectionStorageKey(USER_ID) }))
    })

    expect(result.current.rollState?.pendingThreadId).toBe(9)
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
