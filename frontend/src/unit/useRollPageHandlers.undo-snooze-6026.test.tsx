import { renderHook, act } from '@testing-library/react'
import { QueryClient } from '@tanstack/react-query'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useRollPageHandlers } from '../pages/RollPage/useRollPageHandlers'
import { readRollSnoozes, writeRollSnoozes } from '../services/api-roll'
import { queryKeys } from '../query/queryKeys'
import type { RollPageState, RollPageStateSetters } from '../pages/RollPage/useRollPageState'

const bootstrapStateLastRead = {
  issue_id: 168,
  issue_number: '168',
  read_at: '2026-12-01T09:28:00Z',
  thread_id: 42,
  thread_title: 'Daredevil',
}

function setup(undoMutate: () => Promise<void>) {
  const clearLastRated = vi.fn()
  const queryClient = new QueryClient()
  queryClient.setQueryData(queryKeys.roll.lastRead(), {
    roll_reconciliation: { last_read: bootstrapStateLastRead },
  })
  const hook = renderHook(() =>
    useRollPageHandlers({
      // SAFETY: undo never reads page state; an empty object is the intended stub.
      state: {} as RollPageState & RollPageStateSetters,
      undoSessionId: 7,
      rating: {
        lastRated: { title: 'Daredevil', issueNumber: '168', rating: 3.5, threadId: 42 },
        enterRatingView: vi.fn(),
        clearLastRated,
      },
      refetchUndoSnapshots: vi.fn().mockResolvedValue({
        data: { snapshots: [{ id: 5, description: 'Rated' }] },
      }),
      undo: { mutate: undoMutate },
      queryClient,
      showToast: vi.fn(),
    }),
  )
  return { hook, queryClient }
}

describe('handleUndoRating browser snooze (#6026)', () => {
  beforeEach(() => writeRollSnoozes([42, 99]))
  afterEach(() => writeRollSnoozes([]))

  it('lifts only the undone rating series snooze after a successful undo', async () => {
    const { hook } = setup(vi.fn().mockResolvedValue(undefined))
    await act(async () => {
      await hook.result.current.handleUndoRating()
    })
    expect(readRollSnoozes()).toEqual([99])
  })

  it('keeps the snooze when the undo request fails', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    const { hook } = setup(vi.fn().mockRejectedValue(new Error('boom')))
    await act(async () => {
      await hook.result.current.handleUndoRating()
    })
    expect(readRollSnoozes()).toEqual([42, 99])
  })

  it('clears the cached Last read before the refresh lands (snooze shelf derives from the cookie)', async () => {
    const { hook, queryClient } = setup(vi.fn().mockResolvedValue(undefined))

    await act(async () => {
      await hook.result.current.handleUndoRating()
    })

    expect(queryClient.getQueryData(queryKeys.roll.lastRead())).toBeNull()
    expect(readRollSnoozes()).toEqual([99])
  })
})
