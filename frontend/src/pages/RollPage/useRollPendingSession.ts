import { useEffect } from 'react'
import type { RollPoolThread } from '../../types/rollPool'
import type { RollPendingSelection } from '../../state/rollPendingSelection'
import type { RollPageState, RollPageStateSetters } from './useRollPageState'
import type { ThreadMetadata } from './types'

interface UseRollPendingSessionParams {
  state: RollPageState & RollPageStateSetters
  /** Browser-owned pending selection; null when no offer is pending. */
  selection: RollPendingSelection | null
  rollPool: RollPoolThread[]
}

/**
 * Hydrates the browser-owned pending selection into the rating view (#6493).
 * The selection is restored from browser storage across reloads and synced
 * across tabs, so this hook issues no request: it restores the full rating
 * context from the persisted offer plus any matching pool face.
 */
export function useRollPendingSession({ state, selection, rollPool }: UseRollPendingSessionParams): void {
  const {
    suppressPendingAutoOpenRef,
    selectedThreadId,
    activeRatingThread,
    isRatingView,
    setSelectedThreadId,
    setRolledResult,
    setActiveRatingThread,
    setRating,
    setErrorMessage,
    setIsRatingView,
    setIsActionSheetOpen,
    setIsOverrideOpen,
    setIsDieModalOpen,
  } = state

  const pendingThreadId = selection?.threadId ?? null
  const pendingIssueId = selection?.issueId ?? null
  const pendingResult = selection?.result ?? null

  useEffect(() => {
    if (suppressPendingAutoOpenRef.current) return
    if (!pendingThreadId) return

    const pendingId = Number(pendingThreadId)

    const isCurrentPendingSelection = Number(selectedThreadId) === pendingId
    const hasHydratedPendingMetadata = Boolean(activeRatingThread?.title)

    if (isRatingView && isCurrentPendingSelection && hasHydratedPendingMetadata) return

    const pendingFromPool = rollPool.length > 0
      ? rollPool.find((thread) => thread.id === pendingId)
      : undefined

    // The persisted selection carries the offered issue/title; the pool face
    // (when it still names the same issue) adds series-level metadata.
    const poolMatchesSelection = pendingFromPool != null
      && (pendingIssueId == null || pendingFromPool.issue_id === pendingIssueId)
    const pendingMetadata: ThreadMetadata | null = selection?.title || poolMatchesSelection
      ? {
          id: pendingId,
          title: selection?.title ?? pendingFromPool?.title ?? '',
          issues_remaining: selection?.issuesRemaining ?? 0,
          queue_position: selection?.queuePosition ?? 0,
          total_issues: selection?.totalIssues ?? null,
          reading_progress: selection?.readingProgress ?? null,
          issue_id: selection?.issueId ?? pendingFromPool?.issue_id ?? null,
          issue_number: selection?.issueNumber ?? pendingFromPool?.issue_number ?? null,
          next_issue_id: selection?.nextIssueId ?? null,
          next_issue_number: selection?.nextIssueNumber ?? null,
          last_rolled_result: pendingResult,
        }
      : null
    const shouldInitializeRatingView = !isRatingView || !isCurrentPendingSelection

    setSelectedThreadId(pendingId)
    if (pendingResult !== null && pendingResult !== undefined) setRolledResult(pendingResult)
    if (pendingMetadata && pendingMetadata.title) {
      setActiveRatingThread({
        id: pendingMetadata.id ?? pendingId,
        title: pendingMetadata.title,
        issues_remaining: pendingMetadata.issues_remaining ?? 0,
        queue_position: pendingMetadata.queue_position ?? 0,
        total_issues: pendingMetadata.total_issues ?? null,
        reading_progress: pendingMetadata.reading_progress ?? null,
        issue_id: pendingMetadata.issue_id ?? null,
        issue_number: pendingMetadata.issue_number ?? null,
        issue_number_alias: pendingMetadata.issue_number_alias ?? null,
        provider_issue_number: pendingMetadata.provider_issue_number ?? null,
        next_issue_id: pendingMetadata.next_issue_id ?? null,
        next_issue_number: pendingMetadata.next_issue_number ?? null,
        last_rolled_result: pendingMetadata.last_rolled_result ?? pendingResult,
      })
    }
    if (shouldInitializeRatingView) {
      setRating(3.0)
      setErrorMessage('')
      setIsRatingView(true)
    }
    setIsActionSheetOpen(false)
    setIsOverrideOpen(false)
    setIsDieModalOpen(false)
  }, [
    pendingThreadId,
    pendingIssueId,
    pendingResult,
    selection,
    rollPool,
    activeRatingThread,
    isRatingView,
    selectedThreadId,
    suppressPendingAutoOpenRef,
    setSelectedThreadId,
    setRolledResult,
    setActiveRatingThread,
    setRating,
    setErrorMessage,
    setIsRatingView,
    setIsActionSheetOpen,
    setIsOverrideOpen,
    setIsDieModalOpen,
  ])
}
