import { renderHook, act } from '@testing-library/react'
import { QueryClient } from '@tanstack/react-query'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useRollPageHandlers } from '../pages/RollPage/useRollPageHandlers'
import { readRollSnoozes, writeRollSnoozes } from '../services/api-roll'
import type { RollPageState, RollPageStateSetters } from '../pages/RollPage/useRollPageState'

function setup(undoMutate: () => Promise<void>) {
  const clearLastRated = vi.fn()
  const hook = renderHook(() =>
    useRollPageHandlers({
      // SAFETY: undo never reads page state; an empty object is the intended stub.
      state: {} as RollPageState & RollPageStateSetters,
      // SAFETY: undo reads only session_id from bootstrap.
      bootstrap: { session_id: 7 } as never,
      rating: {
        lastRated: { title: 'Daredevil', issueNumber: '168', rating: 3.5, threadId: 42 },
        enterRatingView: vi.fn(),
        clearLastRated,
      },
      refetchBootstrap: vi.fn(),
      refetchUndoSnapshots: vi.fn().mockResolvedValue({
        data: { snapshots: [{ id: 5, description: 'Rated' }] },
      }),
      undo: { mutate: undoMutate },
      queryClient: new QueryClient(),
      showToast: vi.fn(),
    }),
  )
  return hook
}

describe('handleUndoRating browser snooze (#6026)', () => {
  beforeEach(() => writeRollSnoozes([42, 99]))
  afterEach(() => writeRollSnoozes([]))

  it('lifts only the undone rating series snooze after a successful undo', async () => {
    const { result } = setup(vi.fn().mockResolvedValue(undefined))
    await act(async () => {
      await result.current.handleUndoRating()
    })
    expect(readRollSnoozes()).toEqual([99])
  })

  it('keeps the snooze when the undo request fails', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    const { result } = setup(vi.fn().mockRejectedValue(new Error('boom')))
    await act(async () => {
      await result.current.handleUndoRating()
    })
    expect(readRollSnoozes()).toEqual([42, 99])
  })
})
