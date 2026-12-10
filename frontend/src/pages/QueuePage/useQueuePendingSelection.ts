import { useContext } from 'react'
import { AuthContext } from '../../contexts/AuthContext'
import type { RollBootstrapResponse } from '../../types/rollBootstrap'
import { useRollPendingSelectionController } from '../../state/rollPendingSelection'
import { useRollPendingSync } from './useRollPendingSync'

/**
 * Page-level wiring for the browser-owned Roll pending selection (#6493/#6494).
 * The selection is partitioned by the signed-in user's id (auth identity
 * first, Bootstrap's user id while auth settles) and shared with Roll, so
 * both pages see the same pending issue across tabs. Extracted so QueuePage
 * stays a thin route composition.
 */
export function useQueuePendingSelection(
  rollBootstrap: RollBootstrapResponse | null | undefined,
  refetchQueue: () => Promise<void>,
) {
  const auth = useContext(AuthContext)
  const pendingUserId = auth?.user?.id ?? rollBootstrap?.user_id ?? null
  const pendingSelection = useRollPendingSelectionController(pendingUserId)
  const rollPendingSync = useRollPendingSync({
    rollBootstrap,
    userId: pendingUserId,
    refetchQueue,
  })
  return { pendingUserId, pendingSelection, rollPendingSync }
}
