import type { QueueRollState } from './useRollPendingSync'
import { useCallback, useMemo } from 'react'
import type { BlockingDependency, ThreadListItem } from '../../types'
import { useNavigate } from 'react-router-dom'
import { canSnoozeSeries } from '../../components/snoozeAvailability'
import { rollApi } from '../../services/api-roll'
import { useReadingBoundaries } from '../../hooks/useReadingBoundaries'
import { indexIssueCards, useIssueCards } from '../../hooks/useIssueCards'
import { readingRecoveryLinks } from '../../utils/recoveryActions'
import QueueThreadCard from './QueueThreadCard'
import { useQueueCrossovers } from './useQueueCrossovers'
import type { useQueueModals } from './useQueueModals'
import type { useQueueThreadActions } from './useQueueThreadActions'

type QueueActions = ReturnType<typeof useQueueThreadActions>
type QueueModals = ReturnType<typeof useQueueModals>
const EMPTY_DEPENDENCIES: BlockingDependency[] = []

interface UseQueueThreadCardsParams {
  /** Row-action handlers from the queue actions module. */
  actions: QueueActions
  /** Active (non-completed) queue rows in server cursor order. */
  activeThreads: ThreadListItem[]
  /** Modal controllers from the queue modals module. */
  modals: QueueModals
  /** Sessionless Roll state, used to resolve per-row snooze state. */
  rollState?: QueueRollState | null
  /** Whether position-based actions (move to front/back, reposition) apply. */
  positionActionsAvailable?: boolean
  /** Current sort mode to determine drag handle visibility. */
  sortBy?: 'position' | 'alphabetical' | 'created'
}

/**
 * Row rendering for the Queue list.
 *
 * This is the one place that knows how a `ThreadListItem` plus the reader's
 * blocking state, crossover groups, and session snoozes become a
 * `QueueThreadCard`. QueuePage stays a thin route composition and only
 * receives the `renderThreadCard` callback that `QueueList` calls per row; the
 * blocking and crossover reads it depends on are owned here too, so the page
 * never holds per-row derived state.
 *
 * @param params - Row actions, active rows, modal controllers, and session snooze state.
 * @returns The per-row render callback for `QueueList` plus the shared boundary
 *   read failure state the page shows once above the list.
 */
export function useQueueThreadCards({
  actions,
  activeThreads,
  modals,
  rollState,
  positionActionsAvailable = true,
  sortBy = 'position',
}: UseQueueThreadCardsParams) {
  const navigate = useNavigate()
  const boundaryThreadIds = useMemo(() => activeThreads.map((thread) => thread.id), [activeThreads])
  const { data: boundaryData, isPending: boundaryPending, isError: boundaryError, refetch: refetchBoundaries } = useReadingBoundaries(boundaryThreadIds)
  const crossovers = useQueueCrossovers(activeThreads)
  // One bounded batch for the visible blocked rows only (never one request per row).
  const blockedIssueIds = useMemo(
    () =>
      activeThreads.flatMap((thread) => {
        const boundary = boundaryData?.threads[thread.id]
        if (!boundary || boundary.state !== 'blocked') return []
        const nextId = boundary.next?.issue.issue_id
        if (Number.isInteger(nextId) && (nextId as number) > 0) return [nextId as number]
        const fallbackId = (boundary.blockers ?? [])
          .flatMap((blocker) => blocker.waiting_on ?? [])
          .find((issue) => Number.isInteger(issue.issue_id) && issue.issue_id > 0)?.issue_id
        return typeof fallbackId === 'number' ? [fallbackId] : []
      }),
    [activeThreads, boundaryData],
  )
  const blockedIssueCards = useIssueCards(blockedIssueIds, { enabled: boundaryData != null })
  const blockedCardsByIssue = useMemo(
    () => indexIssueCards(blockedIssueCards.data),
    [blockedIssueCards.data],
  )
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
      // The canonical Reading List evaluator alone decides automatic blockers.
      // Manual exact-issue actions do not consult this value at all.
      const blockingDependencies = EMPTY_DEPENDENCIES
      const isSnoozed = snoozedThreadIds?.includes(thread.id) ?? false
      const snoozeIcon = isSnoozed ? '🔔' : '😴'
      const snoozeLabel = isSnoozed ? 'Unsnooze' : 'Snooze'
      const snoozeDisabled = !canSnoozeSeries({
        threadId: thread.id,
        isSnoozed,
        pendingThreadId: rollState?.pending_thread_id,
      })

      const nextIssue = canonicalBoundary?.next?.issue
      const fallbackIssue = canonicalBoundary?.blockers
        ?.flatMap((blocker) => blocker.waiting_on ?? [])
        .find((issue) => Number.isInteger(issue.issue_id) && issue.issue_id > 0)
      const recoveryIssue = nextIssue ?? fallbackIssue
      const recoveryIssueId = recoveryIssue?.issue_id
      const recoveryCard =
        typeof recoveryIssueId === 'number' ? blockedCardsByIssue.get(recoveryIssueId) : undefined
      const recoveryLinks = isBlocked && typeof recoveryIssueId === 'number'
        ? readingRecoveryLinks({
            threadId: recoveryIssue.thread_id,
            issueId: recoveryIssueId,
            authoredIssueNumber: recoveryIssue.issue_number,
            mappingState: recoveryCard?.mapping_state,
            hasConfirmedIdentity: recoveryCard?.has_confirmed_identity,
            issueNumberAlias: recoveryCard?.issue_number_alias,
            providerIssueNumber: recoveryCard?.provider_issue_number,
            reasons: canonicalBoundary?.blockers?.map((blocker) => blocker.reason),
            blockers: canonicalBoundary?.blockers?.flatMap((blocker) =>
              (blocker.waiting_on ?? []).map((issue) => ({
                label: blocker.reason,
                threadId: issue.thread_id,
                issueId: issue.issue_id,
                listId: issue.reading_lists?.[0]?.list_id ?? null,
              })),
            ),
          })
        : []

      return (
        <QueueThreadCard
          key={thread.id}
          thread={thread}
          index={index}
          isBlocked={isBlocked}
          blockingDependencies={blockingDependencies}
          readingBoundary={readingBoundary}
          boundaryPending={boundaryPending}
          crossoverGroups={crossovers.groupsForThread(thread.id)}
          crossoverGroupsLoading={crossovers.isPending}
          crossoverGroupsError={crossovers.hasError}
          isDragOver={isDragOver}
          snoozeIcon={snoozeIcon}
          snoozeLabel={snoozeLabel}
          snoozeDisabled={snoozeDisabled}
          onCardClick={() => navigate(`/thread/${thread.id}`)}
          onDragStart={actions.handleDragStart(thread.id)}
          onDragEnd={actions.handleDragEnd}
          onDragOver={actions.handleDragOver(thread.id)}
          onDrop={actions.handleDrop(thread.id, activeThreads)}
          onSnooze={() => void actions.handleSnoozeToggle(thread, isSnoozed)}
          onMoveToFront={() => actions.handleMoveToFront(thread.id)}
          onMoveToBack={() => actions.handleMoveToBack(thread.id)}
          onReposition={() => modals.openRepositionModal(thread)}
          onEdit={() => modals.showEditModal(thread)}
          onDependencies={() => modals.openDependenciesModal(thread)}
          onMigrate={() => modals.openMigrationDialog(thread)}
          onDelete={() => actions.requestDelete(thread)}
          onRemoveFromQueue={() => actions.requestRemove(thread)}
          positionActionsAvailable={positionActionsAvailable}
          sortBy={sortBy}
          recoveryLinks={recoveryLinks}
        />
      )
    },
    [actions, activeThreads, boundaryData, boundaryPending, blockedCardsByIssue, crossovers, modals, navigate, rollState, snoozedThreadIds, positionActionsAvailable, sortBy],
  )

  // One shared failure notice belongs above the list; repeating an error and
  // retry on every row hides nothing but adds an alert per row (#4025 review).
  return {
    renderThreadCard,
    boundaryError,
    retryBoundaries: refetchBoundaries,
  }
}
