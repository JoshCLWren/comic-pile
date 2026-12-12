import { useCallback } from 'react'
import { threadsApi } from '../../services/api-threads'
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
  rating: RatingHandlerSource
  refetchRollPool: () => Promise<void>
}

/**
 * Page-level issue-set handler, split from the route composition for the
 * file-size ratchet. Domain writes and cache invalidation stay exactly as they
 * were; only the call site moved.
 */
export function useRollPageHandlers({
  state,
  rating,
  refetchRollPool,
}: UseRollPageHandlersParams) {
  const handleSetCurrentIssue = useCallback(async (issueNumber: string) => {
    if (!state.selectedThread) return
    try {
      const response = await threadsApi.setCurrentIssue(state.selectedThread.id, issueNumber)
      await refetchRollPool()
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
  }, [state, rating, refetchRollPool])

  return { handleSetCurrentIssue }
}
