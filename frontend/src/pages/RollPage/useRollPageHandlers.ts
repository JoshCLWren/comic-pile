import { useCallback } from 'react'
import type { QueryClient } from '@tanstack/react-query'
import { threadsApi } from '../../services/api-threads'
import type { RollBootstrapResponse } from '../../types/rollBootstrap'
import { removeRollSnooze } from '../../services/api-roll'
import { invalidateAfterUndo } from '../../query/cacheEffects'
import { applyUndoneRollRating } from '../../query/rollUndoEffects'
import type { RollPageState, RollPageStateSetters } from './useRollPageState'
import type { ThreadMetadata } from './types'
import type { PostRateReference } from './components/PostRateCopyPrompt'

interface RatingHandlerSource {
  lastRated: PostRateReference | null
  enterRatingView: (
    threadId: number | null,
    result?: number | null,
    metadata?: ThreadMetadata | null,
  ) => Promise<void>
  clearLastRated: () => void
}

interface UseRollPageHandlersParams {
  state: RollPageState & RollPageStateSetters
  bootstrap: RollBootstrapResponse | null | undefined
  rating: RatingHandlerSource
  refetchBootstrap: () => Promise<RollBootstrapResponse | undefined>
  refetchUndoSnapshots: () => Promise<{
    data?: { snapshots: Array<{ id: number; description?: string | null }> }
  }>
  undo: { mutate: (variables: { sessionId: number; snapshotId: number }) => Promise<void> }
  queryClient: QueryClient
  showToast: (message: string, tone: 'error' | 'success') => void
}

/**
 * Page-level issue-set and undo handlers, split from the route composition for
 * the file-size ratchet. Domain writes and cache invalidation stay exactly as
 * they were; only the call site moved.
 */
export function useRollPageHandlers({
  state,
  bootstrap,
  rating,
  refetchBootstrap,
  refetchUndoSnapshots,
  undo,
  queryClient,
  showToast,
}: UseRollPageHandlersParams) {
  const handleSetCurrentIssue = useCallback(async (issueNumber: string) => {
    if (!state.selectedThread) return
    try {
      const response = await threadsApi.setCurrentIssue(state.selectedThread.id, issueNumber)
      await refetchBootstrap()
      const threadMetadata: ThreadMetadata = {
        id: response.thread_id,
        title: response.title,
        issues_remaining: response.issues_remaining,
        queue_position: response.queue_position,
        total_issues: response.total_issues,
        reading_progress: response.reading_progress ?? null,
        issue_id: response.issue_id,
        issue_number: response.issue_number,
        next_issue_id: response.next_issue_id,
        next_issue_number: response.next_issue_number,
        last_rolled_result: null,
      }
      state.suppressPendingAutoOpenRef.current = true
      await rating.enterRatingView(response.thread_id, null, threadMetadata)
    } catch (error) {
      console.error('Set current issue failed:', error)
      throw error
    }
  }, [state, rating, refetchBootstrap])

  const handleUndoRating = useCallback(async () => {
    const rated = rating.lastRated
    const sessionId = bootstrap?.session_id
    if (!rated || sessionId == null) return

    try {
      const freshSnapshots = await refetchUndoSnapshots()
      const snapshot = freshSnapshots.data?.snapshots[0]
      if (!snapshot || snapshot.description === 'Session start') {
        showToast('No undo point is recorded for this rating.', 'error')
        return
      }

      await undo.mutate({ sessionId, snapshotId: snapshot.id })
      showToast(`Rating for "${rated.title} ${rated.issueNumber}" has been undone`, 'success')
      // Drop the notice before the refresh lands: the restored state is the
      // one the reader asked for, and keeping a "you just rated" prompt up
      // over a state where the rating no longer exists is the stale read #3194.
      rating.clearLastRated()
      // Rating below the threshold wrote a browser snooze for this series; the
      // undone rating no longer justifies it, and the snooze count is what
      // drives the pool offset at the d20 cap (#6026).
      if (rated.threadId != null) {
        removeRollSnooze(rated.threadId)
        // Correct the rendered snooze shelf/count and Last read immediately;
        // the invalidation below reconciles with the server.
        applyUndoneRollRating(queryClient, rated.threadId)
      }
      await invalidateAfterUndo(queryClient)
    } catch (error) {
      console.error('Undo failed:', error)
      showToast('Failed to undo rating. Please try again.', 'error')
    }
  }, [rating, bootstrap, refetchUndoSnapshots, undo, queryClient, showToast])

  return { handleSetCurrentIssue, handleUndoRating }
}
