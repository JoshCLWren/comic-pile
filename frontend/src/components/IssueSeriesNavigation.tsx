import { useEffect, useMemo } from 'react'
import { useThreadIssuePages } from '../hooks/useThreadIssues'
import type { Issue } from '../types'

interface IssueSeriesNavigationProps {
  /** The open publishing thread. Navigation never leaves this thread. */
  threadId: number
  /** The exact issue currently shown in the drawer. */
  currentIssue: Issue
  onSelectIssue: (issue: Issue) => void
  /** True while an edit is saving; switching then would discard the editor. */
  disabled?: boolean
}

const buttonClass =
  'min-h-11 min-w-0 rounded-lg border border-[var(--theme-border)] px-3 text-sm font-bold text-[var(--theme-text-primary)] transition-colors hover:bg-[var(--theme-bg-hover)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] disabled:cursor-not-allowed disabled:opacity-40 disabled:hover:bg-transparent'

/**
 * Previous/Next for the exact-issue drawer (#6669).
 *
 * The controls walk the open publishing thread's own issue list in its stored
 * order. Every row is filtered to `threadId` before it can become a navigation
 * target, so a neighboring series is never selected even if a cache entry
 * contains one. The first and last row disable the matching control.
 *
 * Pages load only as far as the open issue and one lookahead row require: a
 * long series never fetches its whole list just to open the drawer.
 */
export default function IssueSeriesNavigation({
  threadId,
  currentIssue,
  onSelectIssue,
  disabled = false,
}: IssueSeriesNavigationProps) {
  const series = useThreadIssuePages(threadId)

  const items = useMemo(
    () => series.issues.filter((candidate) => candidate.thread_id === threadId),
    [series.issues, threadId],
  )
  const index = items.findIndex((candidate) => candidate.id === currentIssue.id)
  const previous = index > 0 ? items[index - 1] : undefined
  const next = index >= 0 && index < items.length - 1 ? items[index + 1] : undefined

  const hasNextPage = series.hasNextPage
  const isFetchingNextPage = series.isFetchingNextPage
  const isFetchNextPageError = series.isFetchNextPageError
  const fetchNextPage = series.fetchNextPage

  // Resolve the open issue's page (a deep issue may live beyond page one) and
  // keep exactly one page of lookahead so Next knows whether a neighbor exists.
  useEffect(() => {
    if (isFetchNextPageError || !hasNextPage || isFetchingNextPage) return
    if (index < 0 || index === items.length - 1) {
      void fetchNextPage()
    }
  }, [
    fetchNextPage,
    hasNextPage,
    index,
    isFetchNextPageError,
    isFetchingNextPage,
    items.length,
  ])

  if (items.length === 0) return null

  const select = (target: Issue | undefined) => {
    if (target == null || target.thread_id !== threadId) return
    onSelectIssue(target)
  }

  return (
    <nav
      aria-label="Adjacent issues in this series"
      data-testid="queue-issue-series-navigation"
      className="flex items-center justify-between gap-2"
    >
      <button
        type="button"
        onClick={() => select(previous)}
        disabled={disabled || previous == null}
        aria-label={previous ? `Previous issue #${previous.issue_number}` : 'Previous issue, start of series'}
        className={buttonClass}
      >
        <span aria-hidden="true">‹ </span>
        Previous{previous ? ` #${previous.issue_number}` : ''}
      </button>
      <button
        type="button"
        onClick={() => select(next)}
        disabled={disabled || next == null}
        aria-label={next ? `Next issue #${next.issue_number}` : 'Next issue, end of series'}
        className={buttonClass}
      >
        Next{next ? ` #${next.issue_number}` : ''}
        <span aria-hidden="true"> ›</span>
      </button>
    </nav>
  )
}
