import type { ComponentProps } from 'react'
import { BulkTagToolbar } from '../../components/Tags/BulkTagToolbar'
import type { IssueTagRowChips } from '../../components/Tags/IssueTagRowChips'
import type { indexIssueCards } from '../../hooks/useIssueCards'
import type { useThreadIssueCreators } from '../../hooks/useThreadIssueCreators'
import type { useThreadIssuePages } from '../../hooks/useThreadIssues'
import type { ManualCreatorCredit, Thread } from '../../types'
import { ThreadIssueRow } from './ThreadIssueRow'

/** What every issue row needs from the page. */
export interface ThreadIssuesPanelRowProps {
  thread: Thread
  issues: ReturnType<typeof useThreadIssuePages>['issues']
  issuesQuery: ReturnType<typeof useThreadIssuePages>
  rowTagsByIssueId: Map<number, ComponentProps<typeof IssueTagRowChips>['data']>
  deepLinkedIssueId: number | null
  setDeepLinkedIssueId: (issueId: number | null) => void
  bulkSelectMode: boolean
  selectedIssueIds: Set<number>
  handleToggleIssueSelection: (issueId: number) => void
  issueCreatorsByIssueId: ReturnType<typeof useThreadIssueCreators>['creatorsByIssueId']
  seriesCreatorCredits: ManualCreatorCredit[]
  setTagEditorIssue: (issue: { id: number; issue_number: string } | null) => void
  cardsByIssue: ReturnType<typeof indexIssueCards>
}

interface ThreadIssuesPanelProps extends ThreadIssuesPanelRowProps {
  issuesLoaded: boolean
  issuesTotal: number | null | undefined
  issuesExpanded: boolean
  issuesLoading: boolean
  issuesError: boolean
  nextPageToken: string | null | undefined
  bulkNotice: string | null
  setBulkNotice: (notice: string | null) => void
  setSelectedIssueIds: (ids: Set<number>) => void
  handleToggleBulkSelect: () => void
  handleToggleIssues: () => void
  handleLoadMore: () => void
}

/** The Issues panel of a migrated thread: bulk select, expand, rows, and paging. */
export function ThreadIssuesPanel({
  issuesLoaded, issuesTotal, issuesExpanded, issuesLoading, issuesError, nextPageToken, bulkNotice,
  setBulkNotice, setSelectedIssueIds, handleToggleBulkSelect, handleToggleIssues, handleLoadMore,
  ...rowProps
}: ThreadIssuesPanelProps) {
  const { thread, issues, issuesQuery, rowTagsByIssueId, bulkSelectMode, selectedIssueIds } = rowProps
  return (
    <div className="surface-panel p-3 md:p-4 space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 className="text-base font-bold text-[var(--theme-text-primary)]">
          Issues ({issuesLoaded ? issuesTotal : (thread.total_issues ?? issues.length)})
        </h2>
        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={handleToggleBulkSelect}
            aria-pressed={bulkSelectMode}
            className="action-quiet min-h-11 rounded-lg px-3 text-xs font-bold sm:min-h-9"
          >
            {bulkSelectMode ? 'Done' : 'Select'}
          </button>
          <button
            type="button"
            onClick={handleToggleIssues}
            className="action-quiet min-h-11 rounded-lg px-3 text-xs font-bold sm:min-h-9"
          >
            {issuesExpanded ? 'Collapse' : 'Expand'}
          </button>
        </div>
      </div>

      {!issuesExpanded && (
        <p className="text-xs text-[var(--theme-text-dim)]">
          {thread.next_unread_issue_number
            ? `Next up: #${thread.next_unread_issue_number}`
            : 'All issues read'}
        </p>
      )}

        {issuesExpanded && (
          <div className="space-y-2 mt-3">
          {bulkNotice && (
            <p role="status" className="text-xs text-[var(--theme-text-muted)]">
              {bulkNotice}
            </p>
          )}
          {bulkSelectMode && (
            <BulkTagToolbar
              selectedIds={[...selectedIssueIds]}
              onClearSelection={() => setSelectedIssueIds(new Set())}
              onDone={(summary) => setBulkNotice(summary)}
            />
          )}
          {issuesLoading && issues.length === 0 && (
            <p className="text-xs text-[var(--theme-text-dim)]">Loading issues...</p>
          )}

          {issuesError && !issuesLoading && (
            <div className="space-y-2">
              <p className="text-xs text-[var(--theme-error)]">Failed to load issues</p>
              <button
                type="button"
                onClick={() => {
                  void issuesQuery.refetch()
                }}
                className="action-quiet min-h-11 rounded-lg px-3 text-xs font-bold sm:min-h-9"
              >
                Retry
              </button>
            </div>
          )}

          {issuesLoaded && !issuesLoading && !issuesError && issues.length === 0 && (
            <p className="text-xs text-[var(--theme-text-dim)]">No issues yet</p>
          )}

          {issuesLoaded && issues.length > 0 && (
            <div className="space-y-2">
              {issues.map((issue) => {
                const rowTags = rowTagsByIssueId.get(issue.id)
                return (
                  <ThreadIssueRow
                    key={issue.id}
                    issue={issue}
                    rowTags={rowTags}
                    {...rowProps}
                  />
                )
              })}
            </div>
          )}

          {nextPageToken && !issuesLoading && (
            <button
              type="button"
              onClick={handleLoadMore}
              className="action-quiet min-h-11 w-full rounded-lg py-2 text-xs font-bold"
            >
              Load more
            </button>
          )}

          {issuesLoading && issues.length > 0 && (
            <p className="text-xs text-[var(--theme-text-dim)]">Loading more...</p>
          )}
        </div>
      )}
    </div>
  )
}
