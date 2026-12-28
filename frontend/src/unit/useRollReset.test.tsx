import { act, renderHook } from '../test/renderWithQueryClient'
import { QueryClientProvider } from '@tanstack/react-query'
import { type ReactNode, useRef } from 'react'
import { beforeEach, expect, it, vi } from 'vitest'
import { queryClient } from '../query/queryClient'
import { useRollReset } from '../pages/RollPage/useRollReset'
import { useRollPageState } from '../pages/RollPage/useRollPageState'
import type { RatingExitIntent } from '../pages/RollPage/rateTransition'
import type { RollApi } from '../services/apiTypes'

type ResetResult = Awaited<ReturnType<RollApi['reset']>>

/** A committed die reset, the shape the Roll client resolves with. */
const RESET_RESULT: ResetResult = { die: 6, replayed: false }
import {
  readRollPendingSelection,
  useRollPendingSelectionController,
} from '../state/rollPendingSelection'

const USER_ID = 42

function wrapper({ children }: { children: ReactNode }) {
  return <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
}

function seedRollState(state: ReturnType<typeof useRollPageState>) {
  state.setIsRolling(true)
  state.setIsRatingView(true)
  state.setRolledResult(3)
  state.setSelectedThreadId(7)
  state.setActiveRatingThread({
    id: 7,
    title: 'Saga',
    issues_remaining: 4,
    queue_position: 1,
    total_issues: 6,
    reading_progress: null,
    issue_id: 70,
    issue_number: '3',
    next_issue_id: null,
    next_issue_number: null,
    last_rolled_result: 3,
  })
  state.setErrorMessage('Roll failed')
}

function renderRollReset(mutate: () => Promise<ResetResult>) {
  const { result } = renderHook(() => {
    const state = useRollPageState()
    const pendingSelection = useRollPendingSelectionController(USER_ID)
    const exitIntentRef = useRef<RatingExitIntent>('dismissed')
    const reset = useRollReset({
      state,
      resetDiceMutation: { mutate, isPending: false },
      pendingSelection,
      ratingExitIntentRef: exitIntentRef,
    })
    return { state, pendingSelection, exitIntentRef, reset }
  }, { wrapper })

  act(() => {
    seedRollState(result.current.state)
    result.current.pendingSelection.seedFromOffer({
      thread_id: 7,
      title: 'Saga',
      result: 3,
      die_size: 6,
      issues_remaining: 4,
      queue_position: 1,
      total_issues: 6,
      reading_progress: null,
      issue_id: 70,
      issue_number: '3',
      next_issue_id: null,
      next_issue_number: null,
      explanation: null,
    })
  })

  return result
}

beforeEach(() => {
  localStorage.clear()
  queryClient.clear()
})

it('a successful reset clears the Roll state and the pending selection', async () => {
  const mutate = vi.fn<() => Promise<ResetResult>>().mockResolvedValue(RESET_RESULT)
  const result = renderRollReset(mutate)
  expect(readRollPendingSelection(USER_ID)).not.toBeNull()

  let committed: boolean | undefined
  await act(async () => {
    committed = await result.current.reset.handleResetDice()
  })

  expect(committed).toBe(true)
  expect(mutate).toHaveBeenCalledTimes(1)
  expect(result.current.reset.resetDiceError).toBe('')
  expect(result.current.state.isRolling).toBe(false)
  expect(result.current.state.isRatingView).toBe(false)
  expect(result.current.state.rolledResult).toBeNull()
  expect(result.current.state.selectedThreadId).toBeNull()
  expect(result.current.state.activeRatingThread).toBeNull()
  expect(result.current.state.errorMessage).toBe('')
  expect(readRollPendingSelection(USER_ID)).toBeNull()
})

it('a successful reset is a dismissal even after a failed save intent', async () => {
  const mutate = vi.fn<() => Promise<ResetResult>>().mockResolvedValue(RESET_RESULT)
  const result = renderRollReset(mutate)
  result.current.exitIntentRef.current = 'committed'

  await act(async () => {
    await result.current.reset.handleResetDice()
  })

  expect(result.current.exitIntentRef.current).toBe('dismissed')
})

it('a failed reset shows the error and keeps the selection', async () => {
  const mutate = vi
    .fn<() => Promise<ResetResult>>()
    .mockRejectedValue({ response: { data: { detail: 'Die reset failed.' } } })
  const result = renderRollReset(mutate)
  const pendingBefore = readRollPendingSelection(USER_ID)
  expect(pendingBefore?.threadId).toBe(7)

  let committed: boolean | undefined
  await act(async () => {
    committed = await result.current.reset.handleResetDice()
  })

  expect(committed).toBe(false)
  expect(result.current.reset.resetDiceError).toBe('Die reset failed.')
  expect(result.current.state.isRatingView).toBe(true)
  expect(result.current.state.rolledResult).toBe(3)
  expect(result.current.state.selectedThreadId).toBe(7)
  expect(result.current.state.activeRatingThread?.id).toBe(7)
  expect(result.current.state.errorMessage).toBe('Roll failed')
  expect(readRollPendingSelection(USER_ID)).toEqual(pendingBefore)
})

it('a retry after a failure clears the previous error line', async () => {
  const mutate = vi
    .fn<() => Promise<ResetResult>>()
    .mockRejectedValueOnce({ response: { data: { detail: 'Nope.' } } })
    .mockResolvedValueOnce(RESET_RESULT)
  const result = renderRollReset(mutate)

  await act(async () => {
    await result.current.reset.handleResetDice()
  })
  expect(result.current.reset.resetDiceError).toBe('Nope.')

  await act(async () => {
    await result.current.reset.handleResetDice()
  })
  expect(result.current.reset.resetDiceError).toBe('')
  expect(readRollPendingSelection(USER_ID)).toBeNull()
})

it('reports the mutation pending flag for the Reset control', async () => {
  const result = renderRollReset(vi.fn<() => Promise<ResetResult>>().mockResolvedValue(RESET_RESULT))
  expect(result.current.reset.resetDicePending).toBe(false)
})
