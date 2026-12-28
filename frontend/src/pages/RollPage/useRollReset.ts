import { useCallback, useState } from 'react'
import { getApiErrorDetail } from '../../utils/apiError'
import type { RatingExitIntent } from './rateTransition'
import type { RollPendingSelectionController } from '../../state/rollPendingSelection'
import type { RollApi } from '../../services/apiTypes'
import type { RollPageState, RollPageStateSetters } from './useRollPageState'

interface UseRollResetParams {
  state: RollPageState & RollPageStateSetters
  resetDiceMutation: {
    mutate: () => Promise<Awaited<ReturnType<RollApi['reset']>>>
    isPending: boolean
  }
  /** Browser-owned pending selection (#6493); only a committed reset clears it. */
  pendingSelection: RollPendingSelectionController
  /**
   * Why the Rate workspace last closed (#7301). Explicit Reset is a dismissal,
   * so it overwrites any intent a previous save attempt left behind.
   */
  ratingExitIntentRef: { current: RatingExitIntent }
}

/**
 * Owns the explicit Reset control: the die-reset write, the local reset error
 * line, and the Roll state a committed reset clears. Extracted from the page
 * composition for the file-size ratchet; behaviour is unchanged.
 */
export function useRollReset({
  state,
  resetDiceMutation,
  pendingSelection,
  ratingExitIntentRef,
}: UseRollResetParams) {
  const [resetDiceError, setResetDiceError] = useState('')

  const handleResetDice = useCallback(async () => {
    setResetDiceError('')
    try {
      await resetDiceMutation.mutate()
      // Explicit Reset is one of only two unconditional clears (#6493); a
      // failed reset falls into the catch below and keeps the selection.
      pendingSelection.clear()
      // Reset is a dismissal, never a committed save (#7301), even if a
      // previous save attempt failed and left its intent behind.
      ratingExitIntentRef.current = 'dismissed'
      state.setIsRolling(false)
      state.setIsRatingView(false)
      state.setRolledResult(null)
      state.setSelectedThreadId(null)
      state.setActiveRatingThread(null)
      state.setErrorMessage('')
      return true
    } catch (error: unknown) {
      setResetDiceError(getApiErrorDetail(error))
      return false
    }
  }, [resetDiceMutation, state, pendingSelection, ratingExitIntentRef])

  return {
    resetDiceError,
    handleResetDice,
    resetDicePending: resetDiceMutation.isPending,
  }
}
