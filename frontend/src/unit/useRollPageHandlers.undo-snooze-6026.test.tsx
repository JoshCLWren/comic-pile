import { renderHook, act } from '@testing-library/react'
import { QueryClient } from '@tanstack/react-query'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useRollPageHandlers } from '../pages/RollPage/useRollPageHandlers'
import { readRollSnoozes, writeRollSnoozes } from '../services/api-roll'
import { queryKeys } from '../query/queryKeys'
import type { RollBootstrapResponse } from '../types/rollBootstrap'
import type { RollPageState, RollPageStateSetters } from '../pages/RollPage/useRollPageState'

const bootstrapState: RollBootstrapResponse = {
  session_id: 7,
  user_id: 1,
  pending_thread_id: null,
  last_rolled_result: null,
  session_mode: {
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
  },
  active_thread: null,
  roll_pool: [],
  snoozed_threads: [
    { id: 42, title: 'Daredevil' },
    { id: 99, title: 'Saga' },
  ],
  snoozed_count: 2,
  snoozed_thread_ids: [42, 99],
  last_read: {
    issue_id: 168,
    issue_number: '168',
    read_at: '2026-12-01T09:28:00Z',
    thread_id: 42,
    thread_title: 'Daredevil',
  },
}

function setup(undoMutate: () => Promise<void>) {
  const clearLastRated = vi.fn()
  const queryClient = new QueryClient()
  queryClient.setQueryData(queryKeys.roll.bootstrap(), bootstrapState)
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

  it('clears the cached snooze projection and Last read before the refresh lands', async () => {
    const { hook, queryClient } = setup(vi.fn().mockResolvedValue(undefined))

    await act(async () => {
      await hook.result.current.handleUndoRating()
    })

    expect(queryClient.getQueryData<RollBootstrapResponse>(
      queryKeys.roll.bootstrap(),
    )).toMatchObject({
      snoozed_threads: [{ id: 99, title: 'Saga' }],
      snoozed_thread_ids: [99],
      snoozed_count: 1,
      last_read: null,
    })
  })
})
