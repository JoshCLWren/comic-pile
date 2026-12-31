import { useCallback } from 'react'
import { useRollReadNext } from '../../hooks/useRollResources'
import type { RollReadNextDestination } from '../../services/rollResourcesApi'
import type { PostRateReference } from './components/PostRateCopyPrompt'
import type { RollPageState, RollPageStateSetters } from './useRollPageState'

interface UsePostRateReadNextParams {
  state: RollPageState & RollPageStateSetters
  lastRated: PostRateReference | null
  clearLastRated: () => void
  /** False while a rating workspace is open, so no read starts early. */
  enabled: boolean
}

/**
 * Read Next for the Just Rated popup (#8337): resolved only while the
 * popup is open, against the exact rated issue and current canonical
 * eligibility. A null destination omits the action; Undo clears the
 * popup, so no stale continuation survives it. Selecting the destination
 * dismisses the popup and opens the exact owned issue through the
 * existing Read Now flow: nothing is marked read until Save, and no
 * roll is spent reaching it.
 */
export function usePostRateReadNext({
  state,
  lastRated,
  clearLastRated,
  enabled,
}: UsePostRateReadNextParams) {
  const readNext = useRollReadNext(enabled ? lastRated?.issueId ?? null : null)
  const handleReadNext = useCallback(
    (destination: RollReadNextDestination) => {
      clearLastRated()
      state.setSelectedThread({
        id: destination.thread_id,
        title: destination.thread_title,
        issue_id: destination.issue_id,
        issue_number: destination.issue_number,
      })
      state.setIsDirectReadOpen(true)
    },
    [clearLastRated, state],
  )
  return { destination: readNext.data?.destination ?? null, handleReadNext }
}
