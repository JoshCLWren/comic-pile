import { beforeEach, describe, expect, it, vi } from 'vitest'
import { act, renderHook } from '@testing-library/react'
import { useRollPendingSync } from '../pages/QueuePage/useRollPendingSync'
import { writeRollSnoozes } from '../services/api-roll'
import {
  clearAllRollPendingSelections,
  seedRollPendingSelectionFromOffer,
} from '../state/rollPendingSelection'

beforeEach(() => {
  clearAllRollPendingSelections()
  writeRollSnoozes([])
})

describe('useRollPendingSync', () => {
  it('has no pending roll and no snoozes until the reader rolls (browser-owned state)', () => {
    const { result } = renderHook(() =>
      useRollPendingSync({ refetchQueue: vi.fn() }),
    )

    expect(result.current.rollState.pending_thread_id).toBeNull()
    expect(result.current.rollState.snoozed_thread_ids).toEqual([])
  })

  it('derives the pending thread from the browser-owned selection', () => {
    seedRollPendingSelectionFromOffer(null, { thread_id: 99, title: 'Saga' })
    writeRollSnoozes([5])

    const { result } = renderHook(() =>
      useRollPendingSync({ refetchQueue: vi.fn() }),
    )

    expect(result.current.rollState.pending_thread_id).toBe(99)
    expect(result.current.rollState.snoozed_thread_ids).toEqual([5])
  })

  it('sees a selection seeded after mount (same-tab Roll -> Queue handoff)', () => {
    const { result } = renderHook(() =>
      useRollPendingSync({ refetchQueue: vi.fn() }),
    )
    expect(result.current.rollState.pending_thread_id).toBeNull()

    act(() => {
      seedRollPendingSelectionFromOffer(null, { thread_id: 99, title: 'Saga' })
    })

    expect(result.current.rollState.pending_thread_id).toBe(99)
  })

  it('treats a cleared selection as authoritative (post-cancel scenario)', () => {
    seedRollPendingSelectionFromOffer(null, { thread_id: 99, title: 'Saga' })
    const { result } = renderHook(() =>
      useRollPendingSync({ refetchQueue: vi.fn() }),
    )
    expect(result.current.rollState.pending_thread_id).toBe(99)

    act(() => {
      clearAllRollPendingSelections()
    })

    expect(result.current.rollState.pending_thread_id).toBeNull()
  })

  it('refetches the queue on update without any session call', async () => {
    const refetchQueue = vi.fn().mockResolvedValue(undefined)
    const { result } = renderHook(() =>
      useRollPendingSync({ refetchQueue }),
    )

    await result.current.onUpdated()
    await result.current.onRefetchRollState()

    expect(refetchQueue).toHaveBeenCalledTimes(1)
  })
})
