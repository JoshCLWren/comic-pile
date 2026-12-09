import { useCallback, useContext, useState } from 'react'
import type { DragEvent } from 'react'
import type { ThreadListItem } from '../../types'
import { focusSeriesActionsTrigger } from '../../components/seriesActionsTrigger'
import {
  useMoveToBack,
  useMoveToFront,
  useMoveToPosition,
  useShuffleQueue,
} from '../../hooks/useQueue'
import { useDeleteThread, useExcludeThread } from '../../hooks/useThread'
import { rollApi } from '../../services/api-roll'
import { useUnsnooze } from '../../hooks/useRoll'
import type { RollUnsnoozeResponse } from '../../services/apiTypes'

import { AuthContext } from '../../contexts/AuthContext'
import { useToast } from '../../contexts/useToast'
import { invalidateAfterQueueMovement } from '../../query/cacheEffects'
import {
  writeRollPendingSelectionFromOffer,
  type RollPendingSelectionController,
  type RollPendingUserId,
} from '../../state/rollPendingSelection'
import { queryClient } from '../../query/queryClient'
import { getApiErrorDetail, getApiErrorStatus } from '../../utils/apiError'

interface UseQueueThreadActionsParams {
  /**
   * Returns focus to a row's "Series actions" trigger once the queue cache has
   * settled. The reset that follows a queue mutation remounts every row, so
   * the trigger that opened the menu is gone by the time the mutation
   * resolves (issue #3147). Omit to use the default restore below.
   */
  restoreSeriesActionsFocus?: (threadId: number) => void
  /**
   * Browser-owned Roll pending selection controller (#6493). When provided, a
   * Queue snooze seeds the announced replacement roll through it so the Roll
   * page (and a reload) reopen that pick instead of the snoozed series.
   */
  pendingSelection?: RollPendingSelectionController | null
  /** Partition key for the browser-owned selection when no controller is passed. */
  userId?: RollPendingUserId
}

/**
 * Default focus restore for queue row actions. Queue mutations reset the
 * paginated queue cache, so the list unmounts and remounts while the request
 * settles; resolving the trigger by its thread id after the refetched rows
 * paint targets the same control by identity instead of by element instance,
 * so the restore survives the remount and lands on the invoking control's new
 * row position (issue #3147).
 */
function restoreSeriesActionsFocusByThreadId(threadId: number): void {
  requestAnimationFrame(() => {
    focusSeriesActionsTrigger(threadId)
  })
}

/**
 * Injectable seams for the row-action hook tree. Production callers omit
 * `deps` so every seam resolves to the real hook/service; tests substitute
 * deterministic doubles without module mocking.
 */
export interface UseQueueThreadActionsDeps {
  deleteHook?: typeof useDeleteThread
  excludeHook?: typeof useExcludeThread
  moveToFrontHook?: typeof useMoveToFront
  moveToBackHook?: typeof useMoveToBack
  moveToPositionHook?: typeof useMoveToPosition
  shuffleHook?: typeof useShuffleQueue
  reroll?: typeof rollApi.reroll
  unsnooze?: (threadId: number) => Promise<RollUnsnoozeResponse>
  toastHook?: typeof useToast
  pendingSelection?: RollPendingSelectionController | null
  userId?: RollPendingUserId
  /**
   * Optional seam for writing the replacement roll into the browser-owned
   * pending selection. Defaults to `writeRollPendingSelectionFromOffer`.
   */
  writeRollPendingSelection?: (
    userId: RollPendingUserId,
    response: Parameters<typeof writeRollPendingSelectionFromOffer>[1],
  ) => ReturnType<typeof writeRollPendingSelectionFromOffer>
  seedRollPendingSelection?: (response: Parameters<typeof writeRollPendingSelectionFromOffer>[1]) => void
}

interface QueueThreadActionResult {
  draggedThreadId: number | null
  dragOverThreadId: number | null
  reorderError: string | null
  setReorderError: (message: string | null) => void
  handleDragStart: (threadId: number) => (event: DragEvent<HTMLElement>) => void
  handleDragOver: (threadId: number) => (event: DragEvent<HTMLElement>) => void
  handleDrop: (threadId: number, activeThreads: ThreadListItem[]) => (event: DragEvent<HTMLElement>) => void
  handleDragEnd: () => void
  pendingDeleteThread: ThreadListItem | null
  deleteError: string | null
  isDeletePending: boolean
  requestDelete: (thread: ThreadListItem) => void
  confirmDelete: () => Promise<void> | void
  cancelDelete: () => void
  pendingRemoveThread: ThreadListItem | null
  removeError: string | null
  isRemovePending: boolean
  requestRemove: (thread: ThreadListItem) => void
  confirmRemove: () => Promise<void> | void
  cancelRemove: () => void
  isShuffleConfirmOpen: boolean
  shuffleError: string | null
  requestShuffle: () => void
  confirmShuffle: () => Promise<void> | void
  cancelShuffle: () => void
  handleMoveToFront: (threadId: number) => Promise<void> | void
  handleMoveToBack: (threadId: number) => Promise<void> | void
  handleReposition: (threadId: number, targetPosition: number, total: number) => Promise<void> | void
  handleSnoozeToggle: (thread: ThreadListItem, isSnoozed: boolean) => Promise<void> | void
}

/**
 * Owns the row-level mutation handlers and drag-and-drop reorder state for
 * the Queue list. The hook is intentionally presentation-agnostic: callers
 * pass the side-effect collaborators (navigate, refetch) and receive plain
 * event handlers back.
 */
export function useQueueThreadActions(
  params: UseQueueThreadActionsParams,
  deps: UseQueueThreadActionsDeps = {},
): QueueThreadActionResult {
  const {
    restoreSeriesActionsFocus = restoreSeriesActionsFocusByThreadId,
    pendingSelection: pendingSelectionParam,
    userId: userIdParam,
  } = params
  const auth = useContext(AuthContext)
  const {
    deleteHook = useDeleteThread,
    excludeHook = useExcludeThread,
    moveToFrontHook = useMoveToFront,
    moveToBackHook = useMoveToBack,
    moveToPositionHook = useMoveToPosition,
    shuffleHook = useShuffleQueue,
    reroll = rollApi.reroll,
    unsnooze: unsnoozeOverride,
    toastHook = useToast,
    pendingSelection: pendingSelectionDep,
    userId: userIdDep,
    writeRollPendingSelection: writePendingSelectionDep,
    seedRollPendingSelection: seedPendingSelectionDep,
  } = deps
  const pendingSelection = pendingSelectionParam ?? pendingSelectionDep ?? null
  const resolvedUserId = userIdParam ?? userIdDep ?? auth?.user?.id ?? null
  // Unsnooze is a write: it goes through the shared mutation, which owns the
  // roll cache effects in onSuccess.
  const unsnoozeMutation = useUnsnooze()
  const unsnooze = unsnoozeOverride ?? unsnoozeMutation.mutate

  const { showToast } = toastHook()
  const deleteMutation = deleteHook()
  const excludeMutation = excludeHook()
  const moveToFrontMutation = moveToFrontHook()
  const moveToBackMutation = moveToBackHook()
  const moveToPositionMutation = moveToPositionHook()
  const shuffleQueueMutation = shuffleHook()

  const [draggedThreadId, setDraggedThreadId] = useState<number | null>(null)
  const [dragOverThreadId, setDragOverThreadId] = useState<number | null>(null)
  const [reorderError, setReorderError] = useState<string | null>(null)
  const [pendingDeleteThread, setPendingDeleteThread] = useState<ThreadListItem | null>(null)
  const [deleteError, setDeleteError] = useState<string | null>(null)
  const [pendingRemoveThread, setPendingRemoveThread] = useState<ThreadListItem | null>(null)
  const [removeError, setRemoveError] = useState<string | null>(null)
  const [isShuffleConfirmOpen, setIsShuffleConfirmOpen] = useState(false)
  const [shuffleError, setShuffleError] = useState<string | null>(null)

  const handleDragStart = useCallback(
    (threadId: number) => (event: DragEvent<HTMLElement>) => {
      event.dataTransfer.effectAllowed = 'move'
      event.dataTransfer.setData('text/plain', String(threadId))
      setDraggedThreadId(threadId)
      setReorderError(null)
    },
    [],
  )

  const handleDragOver = useCallback(
    (threadId: number) => (event: DragEvent<HTMLElement>) => {
      event.preventDefault()
      setDragOverThreadId(threadId)
    },
    [],
  )

  const handleDrop = useCallback(
    (threadId: number, activeThreads: ThreadListItem[]) =>
      (event: DragEvent<HTMLElement>) => {
        event.preventDefault()
        if (!draggedThreadId || draggedThreadId === threadId) {
          setDragOverThreadId(null)
          return
        }

        setReorderError(null)
        const targetThread = activeThreads.find((thread) => thread.id === threadId)
        if (targetThread) {
          moveToPositionMutation
            .mutate({ id: draggedThreadId, position: targetThread.queue_position })
            .then(() => {
              setReorderError(null)
            })
            .catch((error: unknown) => {
              setReorderError(getApiErrorDetail(error))
            })
        }

        setDraggedThreadId(null)
        setDragOverThreadId(null)
      },
    [draggedThreadId, moveToPositionMutation],
  )

  const handleDragEnd = useCallback(() => {
    setDraggedThreadId(null)
    setDragOverThreadId(null)
  }, [])

  const requestDelete = useCallback((thread: ThreadListItem) => {
    setDeleteError(null)
    setPendingDeleteThread(thread)
  }, [])

  const cancelDelete = useCallback(() => {
    setDeleteError(null)
    setPendingDeleteThread(null)
  }, [])

  const requestRemove = useCallback((thread: ThreadListItem) => {
    setRemoveError(null)
    setPendingRemoveThread(thread)
  }, [])

  const cancelRemove = useCallback(() => {
    setRemoveError(null)
    setPendingRemoveThread(null)
  }, [])

  const confirmRemove = useCallback(async () => {
    if (!pendingRemoveThread) return
    const threadId = pendingRemoveThread.id
    const threadTitle = pendingRemoveThread.title
    setRemoveError(null)
    try {
      // The mutation owns the write and the queue/excluded cache effects; this
      // handler only owns the dialog's own optimistic state and messaging.
      await excludeMutation.mutate(threadId)
      setPendingRemoveThread(null)
      showToast(`Removed "${threadTitle}" from queue`, 'success')
    } catch (err: unknown) {
      const detail = getApiErrorDetail(err)
      setRemoveError(detail)
      showToast(`Failed to remove series: ${detail}`, 'error')
    }
  }, [pendingRemoveThread, excludeMutation, showToast])

  const confirmDelete = useCallback(async () => {
    if (!pendingDeleteThread) return
    const threadId = pendingDeleteThread.id
    const threadTitle = pendingDeleteThread.title
    setDeleteError(null)
    try {
      await deleteMutation.mutate(threadId)
      setPendingDeleteThread(null)
      showToast(`Deleted "${threadTitle}"`, 'success')
    } catch (err: unknown) {
      const detail = getApiErrorDetail(err)
      setDeleteError(detail)
      showToast(`Failed to delete series: ${detail}`, 'error')
    }
  }, [pendingDeleteThread, deleteMutation, showToast])

  const handleMoveToFront = useCallback(
    (threadId: number) => {
      moveToFrontMutation.mutate(threadId)
        .then(() => {
          restoreSeriesActionsFocus(threadId)
        })
        .catch(() => {
          showToast('Failed to move series to front. Please try again.', 'error')
        })
    },
    [moveToFrontMutation, restoreSeriesActionsFocus, showToast],
  )

  const handleMoveToBack = useCallback(
    (threadId: number) => {
      moveToBackMutation.mutate(threadId)
        .then(() => {
          restoreSeriesActionsFocus(threadId)
        })
        .catch(() => {
          showToast('Failed to move series to back. Please try again.', 'error')
        })
    },
    [moveToBackMutation, restoreSeriesActionsFocus, showToast],
  )

  const handleReposition = useCallback(
    (threadId: number, targetPosition: number, total: number) => {
      if (targetPosition < 1 || targetPosition > total) {
        showToast('Invalid position specified. Please choose a valid position.', 'error')
        return
      }
      moveToPositionMutation
        .mutate({ id: threadId, position: targetPosition })
        .catch(() => {
          showToast('Failed to reposition thread. Please try again.', 'error')
        })
    },
    [moveToPositionMutation, showToast],
  )

  const requestShuffle = useCallback(() => {
    setShuffleError(null)
    setIsShuffleConfirmOpen(true)
  }, [])

  const cancelShuffle = useCallback(() => {
    setShuffleError(null)
    setIsShuffleConfirmOpen(false)
  }, [])

  const confirmShuffle = useCallback(async () => {
    try {
      await shuffleQueueMutation.mutate()
      setIsShuffleConfirmOpen(false)
      setShuffleError(null)
    } catch {
      // Keep the confirmation open so the reader can retry without
      // re-clicking SHUFFLE. The reason renders inside the open dialog: the
      // shared toast layer paints below the modal, so a toast here would be
      // invisible on a nearly full-height mobile dialog.
      setShuffleError('Failed to shuffle queue. Please try again.')
    }
  }, [shuffleQueueMutation])

  const handleSnoozeToggle = useCallback(
    async (thread: ThreadListItem, isSnoozed: boolean) => {
      try {
        if (isSnoozed) {
          // Queue unsnooze calls the server endpoint to restore the previous
          // pending roll and revert the die. The endpoint also clears the
          // browser snooze cookie.
          const result = await unsnooze(thread.id)
          if (result.restored) {
            if (pendingSelection) pendingSelection.seedFromOffer(result)
            else if (seedPendingSelectionDep) seedPendingSelectionDep(result)
            else if (writePendingSelectionDep) writePendingSelectionDep(resolvedUserId, result)
            else writeRollPendingSelectionFromOffer(resolvedUserId, result)
          }
          showToast(
            result.restored
              ? `Restored "${thread.title}" as the pending roll.`
              : `Unsnoozed "${thread.title}". Your current roll was left as is.`,
            'success',
          )
        } else {
          // The canonical Rust offer atomically records the pending reroll
          // snooze, advances the die, and selects the replacement. The legacy
          // v1 snooze clears session.pending_thread_id without selecting a new
          // offer, which loses a native pending roll (#4589).
          const offer = await reroll(thread.id)
          if (pendingSelection) pendingSelection.seedFromOffer(offer)
          else if (seedPendingSelectionDep) seedPendingSelectionDep(offer)
          else if (writePendingSelectionDep) writePendingSelectionDep(resolvedUserId, offer)
          else writeRollPendingSelectionFromOffer(resolvedUserId, offer)
          showToast(`Snoozed "${thread.title}" and rolled "${offer.title}". Open Roll to read it.`, 'success')
        }
        // Native reroll/unsnooze do not own a session query refresh, so Queue must
        // invalidate it here.
        await invalidateAfterQueueMovement(queryClient)
        // Snooze/unsnooze resets the paginated queue cache, so the row remounts; the
        // id-based restore lands on the refetched trigger (#3147).
        restoreSeriesActionsFocus(thread.id)
      } catch (error: unknown) {
        console.error('Snooze action failed:', error)
        if (!isSnoozed && getApiErrorStatus(error) === 409) {
          await invalidateAfterQueueMovement(queryClient).catch(() => undefined)
        }
        showToast(
          `Failed to ${isSnoozed ? 'unsnooze' : 'snooze'} thread: ${getApiErrorDetail(error)}`,
          'error',
        )
      }
    },
    [reroll, unsnooze, restoreSeriesActionsFocus, showToast, pendingSelection, resolvedUserId, writePendingSelectionDep, seedPendingSelectionDep],
  )

  return {
    draggedThreadId,
    dragOverThreadId,
    reorderError,
    setReorderError,
    handleDragStart,
    handleDragOver,
    handleDrop,
    handleDragEnd,
    pendingDeleteThread,
    deleteError,
    isDeletePending: deleteMutation.isPending,
    requestDelete,
    confirmDelete,
    cancelDelete,
    pendingRemoveThread,
    removeError,
    isRemovePending: excludeMutation.isPending,
    requestRemove,
    confirmRemove,
    cancelRemove,
    isShuffleConfirmOpen,
    shuffleError,
    requestShuffle,
    confirmShuffle,
    cancelShuffle,
    handleMoveToFront,
    handleMoveToBack,
    handleReposition,
    handleSnoozeToggle,
  }
}
