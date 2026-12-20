import { useCallback } from 'react'
import { useToast } from '../../contexts/useToast'
import type { MoveToPositionPayload, ThreadListItem } from '../../types'

interface UseQueueRepositionParams {
  /** Thread the reposition dialog is showing, or null once it closes. */
  repositioningThread: ThreadListItem | null
  closeRepositionModal: () => void
  /** Authoritative active queue size the one-based destination is validated against. */
  queueSize: number
  /** Queue move mutation, owned by the page so hook order stays stable. */
  moveToPosition: (input: MoveToPositionPayload) => Promise<unknown>
}

interface UseQueueRepositionResult {
  handleRepositionConfirm: (targetPosition: number) => Promise<void>
}

/**
 * Submit handler for the Queue reposition dialog (#7625).
 *
 * `PositionSlider` already resolved the reader-visible destination, so this
 * hook only validates the one-based ordinal, closes the dialog and sends it.
 * The dialog closes before the PATCH settles: the request carries the shared
 * preview/commit target, and keeping the dialog open over a refetching queue
 * let a second drag compute from a stale position.
 */
export function useQueueReposition({
  repositioningThread,
  closeRepositionModal,
  queueSize,
  moveToPosition,
}: UseQueueRepositionParams): UseQueueRepositionResult {
  const { showToast } = useToast()

  const handleRepositionConfirm = useCallback(
    async (targetPosition: number) => {
      if (!repositioningThread) return
      if (targetPosition < 1 || targetPosition > queueSize) {
        showToast('Invalid position specified. Please choose a valid position.', 'error')
        return
      }
      closeRepositionModal()
      try {
        await moveToPosition({
          id: repositioningThread.id,
          position: targetPosition,
        })
      } catch {
        showToast('Failed to reposition thread. Please try again.', 'error')
      }
    },
    [repositioningThread, closeRepositionModal, moveToPosition, queueSize, showToast],
  )

  return { handleRepositionConfirm }
}
