import { useCallback, useRef, useState } from 'react'
import { issuesApi } from '../../services/api-issues'
import { getApiErrorDetail } from '../../utils/apiError'
import type { Issue } from '../../types'
import type { RollBootstrapResponse, RollBootstrapThread } from '../../types/rollBootstrap'
import type { RollPageState, RollPageStateSetters } from './useRollPageState'
import type { ThreadMetadata } from './types'

interface UseManualDirectReadParams {
  state: RollPageState & RollPageStateSetters
  bootstrap?: RollBootstrapResponse | null
  /** The canonical page-level rating entry, shared with rolled offers. */
  enterRatingView: (
    threadId: number | null,
    result?: number | null,
    metadata?: ThreadMetadata | null,
  ) => Promise<void>
  /** Counter-only series need the existing tracking setup flow before a read. */
  onTrackingRequired: (thread: RollBootstrapThread) => void
}

/**
 * Resolves the exact owned issue behind an explicit Roll Read Now and enters
 * the page-level rating workspace (#6030).
 *
 * This is a read-only entry path: the lookup never creates a pending Roll
 * offer, rolls the die, or writes a read. The exact issue id carried by the
 * initiating control wins over the series frontier, and a missing id is
 * resolved from the owner's next unread issue or reported explicitly. The
 * rating view's save path owns the later direct write.
 */
export function useManualDirectRead({
  state,
  bootstrap,
  enterRatingView,
  onTrackingRequired,
}: UseManualDirectReadParams) {
  const [error, setError] = useState<string | null>(null)
  const [isResolving, setIsResolving] = useState(false)
  const lastRequestRef = useRef<{ thread: RollBootstrapThread; issueId: number | null } | null>(null)
  const inFlightRef = useRef(false)

  const clearError = useCallback(() => setError(null), [])
  const reportManualReadError = useCallback((message: string) => setError(message), [])

  const openManualDirectRead = useCallback(
    async (thread: RollBootstrapThread | null, explicitIssueId?: number | null) => {
      if (!thread || inFlightRef.current) return
      inFlightRef.current = true
      const issueId = explicitIssueId ?? thread.issue_id ?? null
      lastRequestRef.current = { thread, issueId }
      setError(null)
      setIsResolving(true)

      try {
        const active =
          bootstrap?.active_thread?.id === thread.id ? bootstrap.active_thread : null
        let issue: Issue | null = null
        if (issueId != null) {
          issue = await issuesApi.get(issueId)
          if (issue.thread_id !== thread.id) {
            throw new Error('This issue does not belong to the selected series.')
          }
        } else {
          const page = await issuesApi.list(thread.id, { status: 'unread', page_size: 1 })
          issue = page.issues[0] ?? null
        }

        if (!issue) {
          const remaining = active?.issues_remaining ?? 0
          if (remaining > 0) {
            onTrackingRequired(thread)
            return
          }
          setError('No unread tracked issue remains for this series.')
          return
        }

        // Carry the exact issue identity into the canonical rating workspace.
        // No die result is supplied, so the UI can never claim a roll happened.
        const metadata: ThreadMetadata = {
          id: thread.id,
          title: thread.title,
          format: thread.format || active?.format || '',
          issues_remaining: active?.issues_remaining ?? 0,
          queue_position: active?.queue_position ?? 0,
          total_issues: active?.total_issues ?? null,
          reading_progress: active?.reading_progress ?? null,
          issue_id: issue.id,
          issue_number: issue.issue_number ?? thread.issue_number ?? null,
          issue_number_alias: null,
          provider_issue_number: null,
          next_issue_id: null,
          next_issue_number: null,
          last_rolled_result: null,
        }
        await enterRatingView(thread.id, null, metadata)
        // `enterRatingView` clears pending auto-open for rolled sessions. A
        // manual session must keep an unrelated pending offer suppressed: it
        // stays server-side but cannot replace the exact issue on screen.
        state.suppressPendingAutoOpenRef.current = true
        state.setManualDirectRead({ threadId: thread.id, issueId: issue.id })
        // Direct reads keep the shared card's default rather than the rolled
        // workspace's lower starting point (#5756 / MQA-ROLL-017).
        state.setRating(3.5)
      } catch (error: unknown) {
        setError(getApiErrorDetail(error) || 'Could not load the exact owned issue.')
      } finally {
        inFlightRef.current = false
        setIsResolving(false)
      }
    },
    [bootstrap, enterRatingView, onTrackingRequired, state],
  )

  const retryManualDirectRead = useCallback(() => {
    const last = lastRequestRef.current
    if (last) void openManualDirectRead(last.thread, last.issueId)
  }, [openManualDirectRead])

  return {
    error,
    isResolving,
    clearError,
    reportManualReadError,
    openManualDirectRead,
    retryManualDirectRead,
  }
}
