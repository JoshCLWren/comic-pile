import type { NavigateFunction } from 'react-router-dom'
import { queryClient } from '../../query/queryClient'
import { queryKeys } from '../../query/queryKeys'
import {
  canSnoozeSeries,
  SNOOZE_REQUIRES_PENDING_SERIES_REASON,
} from '../../components/snoozeAvailability'
import { getApiErrorDetail } from '../../utils/apiError'
import type { RollPoolThread } from '../../types/roll'
import type { RollResponse } from '../../types'
import type { RollUnsnoozeResponse } from '../../services/apiTypes'
import type { SnoozeMutationOutcome } from '../../hooks/useSnooze'
import { readRollSnoozes } from '../../services/api-roll'
import type { RollPendingSelectionController } from '../../state/rollPendingSelection'
import type { RollPageState, RollPageStateSetters } from './useRollPageState'

export interface RollMutations {
  setDieMutation: { mutate: (die: number) => Promise<void>; isPending: boolean }
  rollMutation: { mutate: () => Promise<RollResponse>; isPending: boolean; refreshPoolAfterResult?: () => void }
  rerollMutation: { mutate: (expectedPendingThreadId?: number) => Promise<RollResponse>; isPending: boolean }
  snoozeMutation: {
    mutate: (expectedPendingThreadId?: number) => Promise<SnoozeMutationOutcome>
    isPending: boolean
    retryRefresh?: () => Promise<boolean>
  }
  moveToFrontMutation: { mutate: (id: number) => Promise<void>; isPending: boolean }
  moveToBackMutation: { mutate: (id: number) => Promise<void>; isPending: boolean }
  shuffleQueueMutation: { mutate: () => Promise<void>; isPending: boolean }
  unsnoozeMutation: { mutate: (threadId: number) => Promise<RollUnsnoozeResponse>; isPending: boolean }
}

/** Returned handlers for the thread action sheet, die controls and shuffle confirmation. */
export interface RollThreadActions {
  handleThreadClick: (thread: RollPoolThread) => void
  handleShufflePool: () => void
  performShuffle: () => Promise<void>
  handleAction: (action: string, inspectedIssueId?: number) => Promise<void>
  handleSetDie: (die: number) => Promise<boolean>
}

interface UseRollThreadActionsParams {
  state: RollPageState & RollPageStateSetters
  pendingSelection?: RollPendingSelectionController | null
  navigate: NavigateFunction
  mutations: RollMutations
  /**
   * Reports that the committed snooze could not refresh authoritative Roll
   * state. The action sheet has already closed by then, so the page owns the
   * visible recovery surface (a toast with a refresh-only retry).
   */
  onSnoozeRefreshFailed?: (refreshError: unknown) => void
}

/**
 * True when the mutation-owned scoped-resource refresh settled into an error.
 * Reading the already-run refresh's state costs no network request, so the
 * single-refresh contract keeps its feedback: a committed move/shuffle whose
 * pool refresh failed is reported the same way the snooze hook reports an
 * exhausted refresh (#4276), instead of a duplicate refetch whose rejection
 * used to surface through the action catch.
 */
function poolRefreshSettledErrored(): boolean {
  return [
    queryKeys.roll.eligibleIssueIdsAll(),
    queryKeys.roll.issueCardsAll(),
    queryKeys.roll.dieState(),
  ].some((queryKey) =>
    queryClient
      .getQueryCache()
      .findAll({ queryKey })
      .some((query) => query.state.error != null),
  )
}

const POOL_REFRESH_FAILED_REASON =
  'the comics in this roll did not refresh. Refresh the page to see the new order.'

/**
 * Owns the thread action sheet handlers, die selection and the confirmed
 * whole-queue shuffle. Extracted from `useRollActions` (#6860 file-size
 * ratchet); mutations are passed in from the page so this module never
 * creates a second server-state layer.
 */
export function useRollThreadActions({
  state,
  pendingSelection,
  navigate,
  mutations,
  onSnoozeRefreshFailed,
}: UseRollThreadActionsParams): RollThreadActions {
  const {
    selectedThread,
    setSelectedThread,
    closeLayer,
    setIsActionSheetOpen,
    setIsSetCurrentIssueOpen,
    setIsShuffleOpen,
    setShuffleError,
    setErrorMessage,
  } = state
  const {
    setDieMutation,
    snoozeMutation,
    moveToFrontMutation,
    moveToBackMutation,
    shuffleQueueMutation,
    unsnoozeMutation,
  } = mutations

  function handleThreadClick(thread: RollPoolThread) {
    setSelectedThread(thread)
    setIsActionSheetOpen(true)
  }

  /**
   * Opens the whole-queue shuffle confirmation instead of shuffling. The
   * mutation only runs from `performShuffle`, so one click can never reorder the
   * reader's entire queue on its own (issue #3261).
   */
  function handleShufflePool() {
    setShuffleError('')
    setIsShuffleOpen(true)
  }

  async function handleAction(action: string, inspectedIssueId?: number) {
    if (action === 'edit') {
      // Edit leaves Roll for the thread page. Close the full inspection stack,
      // then navigate only after its history entries are consumed, so the
      // queued Back cannot undo the navigation and reopen the drawer.
      const threadId = selectedThread!.id
      closeLayer('sheet', {
        closeCandidates: true,
        onClosed: () => {
          navigate(`/thread/${threadId}`, { state: { openEditModal: true } })
        },
      })
      return
    }
    // A completed action ends the whole inspection: the drawer underneath must
    // not stay open with its backdrop over the page (main closed both). A plain
    // dismiss still goes through `setIsActionSheetOpen(false)` and closes only
    // the sheet.
    closeLayer('sheet', { closeCandidates: true })
    const isSnoozed = readRollSnoozes().includes(selectedThread!.id)

    try {
      switch (action) {
        case 'read': {
          // Explicit Read Now never enters the automatic Roll offer lifecycle.
          // Resolve the exact owned issue in the shared card and write only on Save.
          // When inspection resolved an exact issue id, carry it into the reader so
          // the handoff cannot drift to a different next-unread issue.
          if (inspectedIssueId != null && selectedThread != null) {
            setSelectedThread({ ...selectedThread, issue_id: inspectedIssueId })
          }
          state.setIsDirectReadOpen(true)
          break
        }
        case 'set-current-issue': {
          setIsSetCurrentIssueOpen(true)
          break
        }
        case 'move-front':
          // The useMoveToFront hook already invalidates the retained roll
          // bootstrap, and the bootstrap query is active here, so the mutation
          // settles with one authoritative refresh. An explicit `refetch()`
          // after the invalidation sent the bootstrap endpoint a second,
          // identical refresh (re-ran the in-flight session POST too).
          await moveToFrontMutation.mutate(selectedThread!.id)
          if (poolRefreshSettledErrored()) {
            setErrorMessage(`Moved ${selectedThread!.title}, but ${POOL_REFRESH_FAILED_REASON}`)
          }
          break
        case 'move-back':
          // Same single-refresh ownership as `move-front` above: the move hook
          // owns the queue-movement invalidation pass; no caller refresh.
          await moveToBackMutation.mutate(selectedThread!.id)
          if (poolRefreshSettledErrored()) {
            setErrorMessage(`Moved ${selectedThread!.title}, but ${POOL_REFRESH_FAILED_REASON}`)
          }
          break
        case 'snooze': {
          if (isSnoozed) {
            // The server endpoint removes the snooze (restoring the pending
            // roll and die when it is still the latest action) and the client
            // clears the browser cookie. The mutation refreshes die state. A
            // restored pending roll is seeded into the browser selection so
            // the Roll page can reopen it like any other offer (#6493).
            const restored = await unsnoozeMutation.mutate(selectedThread!.id)
            if (restored?.restored) pendingSelection?.seedFromOffer(restored)
            break
          }
          // The snooze endpoint acts on the session's pending thread, so the
          // action sheet may only snooze the series the reader rolled. Firing
          // the request for any other pooled series silently snoozed a
          // different series — or failed with a 400 that this handler used to
          // swallow into the console after the sheet had already closed, so the
          // click looked successful and nothing was recorded (#3260).
          if (!canSnoozeSeries({
            threadId: selectedThread!.id,
            isSnoozed,
            pendingThreadId: pendingSelection?.read()?.threadId ?? pendingSelection?.selection?.threadId ?? null,
          })) {
            setErrorMessage(SNOOZE_REQUIRES_PENDING_SERIES_REASON)
            break
          }
          // The id doubles as `expectedPendingThreadId`, which is what lets the
          // snooze hook recover an auth failure and reconcile an ambiguous one.
          // The mutation owns the single authoritative refresh; this handler
          // only reports its outcome so a stale pool is never silent.
          const outcome = await snoozeMutation.mutate(selectedThread!.id)
          // The snooze consumed the pending series: clear the browser
          // selection for that thread (#6493). A failed snooze throws above
          // and keeps the selection.
          pendingSelection?.clearForThread(selectedThread!.id)
          if (!outcome.refreshed) {
            if (onSnoozeRefreshFailed) {
              onSnoozeRefreshFailed(outcome.refreshError)
            } else {
              setErrorMessage(getApiErrorDetail(outcome.refreshError))
            }
          }
          break
        }
      }
    } catch (error) {
      console.error('Action failed:', error)
      // The sheet already closed by this point, so a console-only failure left
      // the reader believing a no-op action had worked. Surface the reason
      // instead (#3260).
      setErrorMessage(getApiErrorDetail(error))
    }
  }

  async function handleSetDie(die: number) {
    // Die selection is render-derived from the scoped die-state query; the
    // `useSetDie` mutation invalidates that query (via
    // `invalidateAfterRollDieModeUpdate`), so the header picks up the new
    // die after the invalidated refetch without a bootstrap round-trip.
    try {
      await setDieMutation.mutate(die)
      return true
    } catch (error: unknown) {
      setErrorMessage(getApiErrorDetail(error))
      return false
    }
  }

  /**
   * Runs the confirmed whole-queue shuffle. The confirmation only closes once
   * the mutation succeeds, so a failure leaves the dialog in place and the
   * reader can retry without re-discovering the button. The reason renders
   * inside the dialog: a toast paints below the modal layer, and a native
   * `alert` blocks the page and is invisible to QA automation (issue #4193).
   */
  async function performShuffle() {
    try {
      // `useShuffleQueue` invalidates the retained roll bootstrap and the
      // query is active here, so the mutation settles with one authoritative
      // refresh; this handler must not issue a second one. A pool refresh
      // that failed inside that pass is reported here (no extra request) the
      // same way the snooze hook reports an exhausted refresh (#4276).
      await shuffleQueueMutation.mutate()
      if (poolRefreshSettledErrored()) {
        setShuffleError(`Shuffled, but ${POOL_REFRESH_FAILED_REASON}`)
        return
      }
      setShuffleError('')
      setIsShuffleOpen(false)
    } catch (error) {
      console.error('Shuffle failed:', error)
      setShuffleError(`Failed to shuffle comics in this roll: ${getApiErrorDetail(error)}`)
    }
  }

  return {
    handleThreadClick,
    handleShufflePool,
    performShuffle,
    handleAction,
    handleSetDie,
  }
}
