import { useContext } from 'react'
import { AuthContext } from '../../contexts/AuthContext'
import type { RollBootstrapResponse } from '../../types/rollBootstrap'
import { useRollPendingSelectionController } from '../../state/rollPendingSelection'

/**
 * Page-level browser-owned Roll pending selection for the Queue. The partition
 * key is the signed-in user's id, falling back to the Roll bootstrap's user id
 * before the auth context settles (#6493, #6555).
 */
export function useQueuePendingSelection(
  rollBootstrap: RollBootstrapResponse | null | undefined,
) {
  const auth = useContext(AuthContext)
  const pendingUserId = auth?.user?.id ?? rollBootstrap?.user_id ?? null
  return useRollPendingSelectionController(pendingUserId)
}
