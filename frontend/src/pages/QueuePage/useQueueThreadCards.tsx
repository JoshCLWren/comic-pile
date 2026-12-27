import type { QueueRollState } from './useRollPendingSync'
import { useCallback, useMemo, useState } from 'react'
import type { BlockingDependency, ThreadListItem } from '../../types'
import { useNavigate } from 'react-router-dom'
import { canSnoozeSeries } from '../../components/snoozeAvailability'
import { rollApi } from '../../services/api-roll'
import { useReadingBoundaries } from '../../hooks/useReadingBoundaries'
import { indexIssueCards, useIssueCards } from '../../hooks/useIssueCards'
import { boundaryRecoveryIssue, boundaryRecoveryLinks } from '../../utils/recoveryActions'
import { readingListReferencesFromBoundary } from '../../utils/readingListReferences'
import QueueThreadCard from './QueueThreadCard'
import type { useQueueModals } from './useQueueModals'
import type { useQueueThreadActions } from './useQueueThreadActions'
import type { QueueIssueSheetRequest } from './useQueueIssueSheet'

type QueueActions = ReturnType<typeof useQueueThreadActions>
type QueueModals = ReturnType<typeof useQueueModals>
const EMPTY_DEPENDENCIES: BlockingDependency[] = []

interface UseQueueThreadCardsParams {
  /** Row-action handlers from the queue actions module. */
  actions: QueueActions
  /** Active (non-completed) queue rows in server cursor order. */
  activeThreads: ThreadListItem[]
  /**
   * Authoritative whole-queue active total, including rows not loaded yet.
   * Used as the destination shown while a "Move to back" PATCH is pending.
   */
  activeQueueCount?: number
  /** Modal controllers from the queue modals module. */
  modals: QueueModals
  /** Sessionless Roll state, used to resolve per-row snooze state. */
  rollState?: QueueRollState | null
  /** Whether position-based actions (move to front/back, reposition) apply. */
  positionActionsAvailable?: boolean
  /** Current sort mode to determine drag handle visibility. */
  sortBy?: 'position' | 'alphabetical' | 'created'
  /** Page-owned phone sheet opener; see `useQueueIssueSheet` (#6666). */
  onOpenIssueSheet?: (request: QueueIssueSheetRequest, origin: HTMLElement | null) => void
}

/**
 * Row rendering for the Queue list.
 *
 * This is the one place that knows how a `ThreadListItem` plus the reader's
 * blocking state and session snoozes become a
 * `QueueThreadCard`. QueuePage stays a thin route composition and only
 * receives the `renderThreadCard` callback that `QueueList` calls per row; the
 * blocking reads it depends on are owned here too, so the page
 * never holds per-row derived state.
 *
 * @param params - Row actions, active rows, modal controllers, and session snooze state.
 * @returns The per-row render callback for `QueueList` plus the shared boundary
 *   read failure state the page shows once above the list.
 */
export function useQueueThreadCards({
  actions,
  activeThreads,
  activeQueueCount,
  modals,
  rollState,
  positionActionsAvailable = true,
  sortBy = 'position',
  onOpenIssueSheet,
}: UseQueueThreadCardsParams) {
  const navigate = useNavigate()
  // Rows whose details region is open. Detail data (blocked-issue cards and
  // covers) is only requested for expanded blocked rows, so a collapsed row
  // never fetches detail it won't render (#7827 acceptance).
  const [expandedThreadIds, setExpandedThreadIds] = useState<Set<number>>(new Set())
  // Reading state (blocked vs available) is needed for every row so the short
  // row can show its Blocked badge on mount; only the detail cards/covers wait
  // for expand (#7827).
  const boundaryThreadIds = useMemo(
    () => activeThreads.map((thread) => thread.id),
    [activeThreads],
  )
  const { data: boundaryData, isPending: boundaryPending, isError: boundaryError, refetch: refetchBoundaries } = useReadingBoundaries(boundaryThreadIds)
  // One bounded batch for the visible blocked rows only (never one request per row).
  const blockedIssueIds = useMemo(
    () =>
      activeThreads.flatMap((thread) => {
        if (!expandedThreadIds.has(thread.id)) return []
        const boundary = boundaryData?.threads[thread.id]
        const recoveryIssue = boundaryRecoveryIssue(boundary)
        if (boundary?.state !== 'blocked') return []
        return [
          ...(recoveryIssue ? [recoveryIssue.issue_id] : []),
          ...boundary.blockers.flatMap((blocker) => blocker.waiting_on?.map((issue) => issue.issue_id) ?? []),
        ]
      }),
    [activeThreads, boundaryData, expandedThreadIds],
  )
  const blockedIssueCards = useIssueCards(blockedIssueIds, { enabled: boundaryData != null })
  const blockedCardsByIssue = useMemo(
    () => indexIssueCards(blockedIssueCards.data),
    [blockedIssueCards.data],
  )
  // The batch for the current ids has answered successfully: an id it left
  // out has no card, so its cover reads "No cover" instead of loading
  // forever. A failed batch settles in error (isFetched, but also isError)
  // and proves nothing about any cover, so it stays unsettled/pending.
  const blockedCardsSettled = blockedIssueCards.isFetched && !blockedIssueCards.isPlaceholderData && !blockedIssueCards.isError
  // Memoized so the render callback keeps a stable identity across renders
  // instead of being invalidated by a fresh array on every session snapshot.
  const snoozedThreadIds = useMemo(
    () => Array.from(new Set([
      ...(rollState?.snoozed_thread_ids ?? []),
      ...activeThreads
        .map((thread) => thread.id)
        .filter((threadId) => rollApi.isTemporarilySnoozed(threadId)),
    ])),
    [activeThreads, rollState],
  )

  const renderThreadCard = useCallback(
    (thread: ThreadListItem, index: number) => {
      const isDragOver = actions.dragOverThreadId === thread.id
      const readingBoundary = boundaryData?.threads[thread.id]
      const canonicalBoundary =
        readingBoundary != null && readingBoundary.state !== 'unavailable' ? readingBoundary : undefined
      const isBlocked = canonicalBoundary?.state === 'blocked'
      const isExpanded = expandedThreadIds.has(thread.id)
      // The canonical Reading List evaluator alone decides automatic blockers.
      // Manual exact-issue actions do not consult this value at all.
      const blockingDependencies = EMPTY_DEPENDENCIES
      const isSnoozed = snoozedThreadIds?.includes(thread.id) ?? false
      const snoozeLabel = isSnoozed ? 'Unsnooze' : 'Snooze'
      const snoozeDisabled = !canSnoozeSeries({
        threadId: thread.id,
        isSnoozed,
        pendingThreadId: rollState?.pendingThreadId,
      })

      const recoveryLinks = boundaryRecoveryLinks(canonicalBoundary, blockedCardsByIssue)
      // Blocked rows render the same exact-id membership links inside the
      // shared boundary explanation; other rows show them directly here so a
      // Reading List reference is followable in both row states.
      const readingListReferences = isBlocked ? [] : readingListReferencesFromBoundary(readingBoundary)

      return (
        <QueueThreadCard
          key={thread.id}
          thread={thread}
          index={index}
          isBlocked={isBlocked}
          blockingDependencies={blockingDependencies}
          readingBoundary={readingBoundary}
          boundaryPending={boundaryPending}
          boundaryCardsByIssue={blockedCardsByIssue}
          boundaryCoversSettled={blockedCardsSettled}
          isDragOver={isDragOver}
          snoozeLabel={snoozeLabel}
          snoozeDisabled={snoozeDisabled}
          onCardClick={() => navigate(`/thread/${thread.id}`)}
          onDragStart={actions.handleDragStart(thread.id)}
          onDragEnd={actions.handleDragEnd}
          onDragOver={actions.handleDragOver(thread.id)}
          onDrop={actions.handleDrop(thread.id, activeThreads)}
          onSnooze={() => void actions.handleSnoozeToggle(thread, isSnoozed)}
          optimisticPosition={actions.pendingMoves[thread.id]}
          isMoving={actions.pendingMoves[thread.id] != null}
          onMoveToFront={() => actions.handleMoveToFront(thread.id)}
          onMoveToBack={() => actions.handleMoveToBack(thread.id, activeQueueCount ?? activeThreads.length)}
          onReposition={() => modals.openRepositionModal(thread)}
          onEdit={() => modals.showEditModal(thread)}
          onDependencies={() => modals.openDependenciesModal(thread)}
          onMigrate={() => modals.openMigrationDialog(thread)}
          onRemoveFromQueue={() => actions.requestRemove(thread)}
          onOpenIssueSheet={onOpenIssueSheet}
          positionActionsAvailable={positionActionsAvailable}
          sortBy={sortBy}
          recoveryLinks={recoveryLinks}
          readingListReferences={readingListReferences}
          expanded={isExpanded}
          onToggleExpanded={() => {
            setExpandedThreadIds((prev) => {
              const next = new Set(prev)
              if (next.has(thread.id)) next.delete(thread.id)
              else next.add(thread.id)
              return next
            })
          }}
        />
      )
    },
    [actions, activeThreads, activeQueueCount, boundaryData, boundaryPending, blockedCardsByIssue, blockedCardsSettled, modals, navigate, rollState, snoozedThreadIds, expandedThreadIds, positionActionsAvailable, sortBy, onOpenIssueSheet],
  )

  // One shared failure notice belongs above the list; repeating an error and
  // retry on every row hides nothing but adds an alert per row (#4025 review).
  return {
    renderThreadCard,
    boundaryError,
    retryBoundaries: refetchBoundaries,
  }
}
