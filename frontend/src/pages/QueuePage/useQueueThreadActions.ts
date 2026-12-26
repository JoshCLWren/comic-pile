import { useCallback, useContext, useRef, useState } from 'react'
import type { DragEvent } from 'react'
import type { ThreadListItem } from '../../types'
import { focusSeriesActionsTrigger } from '../../components/seriesActionsTrigger'
import {
  useMoveToBack,
  useMoveToFront,
  useMoveToPosition,
  useShuffleQueue,
} from '../../hooks/useQueue'
import { useExcludeThread } from '../../hooks/useThread'
import { rollApi } from '../../services/api-roll'
import { useUnsnooze } from '../../hooks/useRoll'
import type { RollUnsnoozeResponse } from '../../services/apiTypes'

import { AuthContext } from '../../contexts/AuthContext'
import { useToast } from '../../contexts/useToast'
import { invalidateAfterQueueMovement } from '../../query/cacheEffects'
import {
  writeRollPendingSelectionFromOffer,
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
   * Partition key for the browser-owned Roll pending selection (#6493). When
   * omitted, the hook resolves the signed-in user's id from AuthContext, so a
   * Queue snooze seeds the announced replacement roll so the Roll page (and a
   * reload) reopens that pick instead of the snoozed series. QueuePage passes
   * the same key its pending sync reads, so the row writes and the row reads
   * always share one partition (#6494).
   */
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
  excludeHook?: typeof useExcludeThread
  moveToFrontHook?: typeof useMoveToFront
  moveToBackHook?: typeof useMoveToBack
  moveToPositionHook?: typeof useMoveToPosition
  shuffleHook?: typeof useShuffleQueue
  reroll?: typeof rollApi.reroll
  unsnooze?: (threadId: number) => Promise<RollUnsnoozeResponse>
  toastHook?: typeof useToast
  userId?: RollPendingUserId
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
  pendingRemoveThread: ThreadListItem | null
  removeError: string | null
  isRemovePending: boolean
  requestRemove: (thread: ThreadListItem) => void
  confirmRemove: () => Promise<void> | void
  cancelRemove: () => void
  isShuffleConfirmOpen: boolean
  /**
   * Pending state of the hook-owned shuffle mutation, surfaced so callers
   * render the Shuffle button/dialog disabled state from the same mutation
   * observer that `confirmShuffle` fires (separate useMutation observers do
   * not share isPending).
   */
  isShufflePending: boolean
  shuffleError: string | null
  requestShuffle: () => void
  confirmShuffle: () => Promise<void> | void
  cancelShuffle: () => void
  /** Optimistic destination ordinal per thread while its move PATCH is pending. */
  pendingMoves: Record<number, number>
  handleMoveToFront: (threadId: number) => Promise<void> | void
  handleMoveToBack: (threadId: number, destination?: number) => Promise<void> | void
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
    userId: userIdParam,
  } = params
  const auth = useContext(AuthContext)
  const {
    excludeHook = useExcludeThread,
    moveToFrontHook = useMoveToFront,
    moveToBackHook = useMoveToBack,
    moveToPositionHook = useMoveToPosition,
    shuffleHook = useShuffleQueue,
    reroll = rollApi.reroll,
    unsnooze: unsnoozeOverride,
    toastHook = useToast,
    userId: userIdDep,
  } = deps
  const resolvedUserId = userIdParam ?? userIdDep ?? auth?.user?.id ?? null
  // Browser-owned Roll pending selection (#6493, #6555). The queue snooze
  // replacement seed writes through it so Roll reopens that pick instead of
  // the snoozed series; tests inject an explicit partition key and every
  // other caller gets the AuthContext user's id.
  const seedReplacement = useCallback(
    (response: Parameters<typeof writeRollPendingSelectionFromOffer>[1]) =>
      writeRollPendingSelectionFromOffer(resolvedUserId, response),
    [resolvedUserId],
  )
  // Unsnooze is a write: it goes through the shared mutation, which owns the
  // roll cache effects in onSuccess.
  const unsnoozeMutation = useUnsnooze()
  const unsnooze = unsnoozeOverride ?? unsnoozeMutation.mutate

  const { showToast } = toastHook()
  const excludeMutation = excludeHook()
  const moveToFrontMutation = moveToFrontHook()
  const moveToBackMutation = moveToBackHook()
  const moveToPositionMutation = moveToPositionHook()
  const shuffleQueueMutation = shuffleHook()

  const [draggedThreadId, setDraggedThreadId] = useState<number | null>(null)
  const [dragOverThreadId, setDragOverThreadId] = useState<number | null>(null)
  const [reorderError, setReorderError] = useState<string | null>(null)
  const [pendingRemoveThread, setPendingRemoveThread] = useState<ThreadListItem | null>(null)
  const [removeError, setRemoveError] = useState<string | null>(null)
  const [isShuffleConfirmOpen, setIsShuffleConfirmOpen] = useState(false)
  const [shuffleError, setShuffleError] = useState<string | null>(null)
  // Optimistic move destination (#7728): the row shows the destination and
  // "Moving…" immediately, then settles on the refreshed queue or snaps back.
  const [pendingMoves, setPendingMoves] = useState<Record<number, number>>({})
  // Each move gets a token so an older request cannot clear a newer marker for
  // the same series (overlapping moves of one row).
  const moveSeqRef = useRef(0)
  const pendingMoveTokensRef = useRef<Record<number, number>>({})

  const markPendingMove = useCallback((threadId: number, destination: number): number => {
    moveSeqRef.current += 1
    const token = moveSeqRef.current
    pendingMoveTokensRef.current[threadId] = token
    setPendingMoves((current) => ({ ...current, [threadId]: destination }))
    return token
  }, [])

  const clearPendingMove = useCallback((threadId: number, token: number) => {
    if (pendingMoveTokensRef.current[threadId] !== token) return
    delete pendingMoveTokensRef.current[threadId]
    setPendingMoves((current) => {
      if (!(threadId in current)) return current
      const next = { ...current }
      delete next[threadId]
      return next
    })
  }, [])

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
          const draggedId = draggedThreadId
          const token = markPendingMove(draggedId, targetThread.queue_position)
          moveToPositionMutation
            .mutate({ id: draggedId, position: targetThread.queue_position })
            .then(() => {
              setReorderError(null)
            })
            .catch((error: unknown) => {
              setReorderError(getApiErrorDetail(error))
            })
            .finally(() => {
              clearPendingMove(draggedId, token)
            })
        }

        setDraggedThreadId(null)
        setDragOverThreadId(null)
      },
    [clearPendingMove, draggedThreadId, markPendingMove, moveToPositionMutation],
  )

  const handleDragEnd = useCallback(() => {
    setDraggedThreadId(null)
    setDragOverThreadId(null)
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
      showToast(`Removed "${threadTitle}" from My Comics`, 'success')
    } catch (err: unknown) {
      const detail = getApiErrorDetail(err)
      setRemoveError(detail)
      showToast(`Failed to remove series: ${detail}`, 'error')
    }
  }, [pendingRemoveThread, excludeMutation, showToast])

  const handleMoveToFront = useCallback(
    (threadId: number) => {
      const token = markPendingMove(threadId, 1)
      return moveToFrontMutation.mutate(threadId)
        .then(() => {
          restoreSeriesActionsFocus(threadId)
        })
        .catch(() => {
          showToast('Failed to move series to front. Please try again.', 'error')
        })
        .finally(() => {
          clearPendingMove(threadId, token)
        })
    },
    [clearPendingMove, markPendingMove, moveToFrontMutation, restoreSeriesActionsFocus, showToast],
  )

  const handleMoveToBack = useCallback(
    (threadId: number, destination?: number) => {
      const token = destination != null ? markPendingMove(threadId, destination) : null
      return moveToBackMutation.mutate(threadId)
        .then(() => {
          restoreSeriesActionsFocus(threadId)
        })
        .catch(() => {
          showToast('Failed to move series to back. Please try again.', 'error')
        })
        .finally(() => {
          if (token != null) clearPendingMove(threadId, token)
        })
    },
    [clearPendingMove, markPendingMove, moveToBackMutation, restoreSeriesActionsFocus, showToast],
  )

  const handleReposition = useCallback(
    (threadId: number, targetPosition: number, total: number) => {
      if (targetPosition < 1 || targetPosition > total) {
        showToast('Invalid position specified. Please choose a valid position.', 'error')
        return
      }
      const token = markPendingMove(threadId, targetPosition)
      return moveToPositionMutation
        .mutate({ id: threadId, position: targetPosition })
        .catch(() => {
          showToast('Failed to reposition thread. Please try again.', 'error')
        })
        .finally(() => {
          clearPendingMove(threadId, token)
        })
    },
    [clearPendingMove, markPendingMove, moveToPositionMutation, showToast],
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
      setShuffleError('Failed to shuffle My Comics. Please try again.')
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
          if (result.restored) seedReplacement(result)
          showToast(
            result.restored
              ? `Restored "${thread.title}" as the pending roll.`
              : `Unsnoozed "${thread.title}". Your current roll was left as is.`,
            'success',
          )
        } else {
          // The canonical Rust offer atomically records the pending reroll
          // snooze, advances the die, and selects the replacement. The legacy
          // v1 snooze cleared the server's pending pointer without selecting a
          // new offer, which lost a native pending roll (#4589).
          const offer = await reroll(thread.id)
          seedReplacement(offer)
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
    [reroll, unsnooze, restoreSeriesActionsFocus, showToast, seedReplacement],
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
    pendingRemoveThread,
    removeError,
    isRemovePending: excludeMutation.isPending,
    requestRemove,
    confirmRemove,
    cancelRemove,
    isShuffleConfirmOpen,
    isShufflePending: shuffleQueueMutation.isPending,
    shuffleError,
    requestShuffle,
    confirmShuffle,
    cancelShuffle,
    pendingMoves,
    handleMoveToFront,
    handleMoveToBack,
    handleReposition,
    handleSnoozeToggle,
  }
}
