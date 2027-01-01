import { useId, useState } from 'react'
import CompactIssueCardTrigger from '../../components/CompactIssueCardTrigger'
import { CblComicFinder } from '../../components/CblSourceFinder'
import { IssueTagRowChips } from '../../components/Tags/IssueTagRowChips'
import type { ThreadIssuesPanelRowProps } from './ThreadIssuesPanel'
import { IssueCreator } from './IssueCreator'

interface ThreadIssueRowProps extends ThreadIssuesPanelRowProps {
  issue: ThreadIssuesPanelRowProps['issues'][number]
  rowTags: ReturnType<ThreadIssuesPanelRowProps['rowTagsByIssueId']['get']>
}

/**
 * One issue row of the series issue list (#8278).
 *
 * The row leads with one canonical identity: the shared covered trigger owns
 * the cover, the full title/issue number, and the concise read/rating state,
 * and its expansion carries the canonical Read / Rate / Match action surface.
 * Nothing above it repeats that identity, cover or status. Secondary actions
 * (issue tag editing, shared reading-list discovery) and detailed metadata
 * (full creator credits, direct and inherited tag provenance) are disclosed
 * behind a per-row details toggle, so an issue with many creators or tags
 * keeps the same compact collapsed shape as every other row.
 */
export function ThreadIssueRow({
  issue, rowTags, thread, deepLinkedIssueId, setDeepLinkedIssueId, bulkSelectMode, selectedIssueIds,
  handleToggleIssueSelection, issueCreatorsByIssueId, seriesCreatorCredits, setTagEditorIssue, cardsByIssue,
  issuesQuery,
}: ThreadIssueRowProps) {
  const [detailsOpen, setDetailsOpen] = useState(false)
  const detailsId = useId()
  return (
    <div
      id={`issue-${issue.id}`}
      tabIndex={-1}
      role="group"
      aria-label={`Issue #${issue.issue_number} in ${thread.title}`}
      onBlur={
        deepLinkedIssueId === issue.id
          ? () => setDeepLinkedIssueId(null)
          : undefined
      }
      className={`min-w-0 rounded-lg border p-2 ${
        issue.status === 'read'
          ? 'bg-[var(--theme-success)]/10 border-[var(--theme-success)]/20'
          : 'bg-[var(--theme-bg-hover)] border-[var(--theme-border)]'
      }${deepLinkedIssueId === issue.id ? ' issue-deep-link-target' : ''}`}
    >
      <div className="flex min-w-0 items-start gap-2">
        {bulkSelectMode && (
          <input
            type="checkbox"
            checked={selectedIssueIds.has(issue.id)}
            onChange={() => handleToggleIssueSelection(issue.id)}
            aria-label={`Select issue #${issue.issue_number}`}
            className="mt-2 h-4 w-4 shrink-0 accent-[var(--theme-comic-accent)]"
          />
        )}
        <div className="min-w-0 flex-1">
          <CompactIssueCardTrigger
            issueId={issue.id}
            card={cardsByIssue.get(issue.id)}
            threadTitle={thread.title}
            issueNumber={issue.issue_number}
            status={issue.status === 'read' ? 'read' : 'unread'}
            onMutated={() => { void issuesQuery.refetch() }}
          />
        </div>
        <button
          type="button"
          onClick={() => setDetailsOpen((open) => !open)}
          aria-expanded={detailsOpen}
          // The details region is only mounted while expanded, so a collapsed
          // row must not dangle an aria-controls IDREF at it (#8166).
          aria-controls={detailsOpen ? detailsId : undefined}
          aria-label={`${detailsOpen ? 'Hide' : 'Show'} details for issue #${issue.issue_number}`}
          className="action-quiet min-h-11 shrink-0 rounded-lg px-3 text-xs font-bold sm:min-h-9"
        >
          {detailsOpen ? 'Hide details' : 'Details'}
        </button>
      </div>
      {detailsOpen && (
        <div
          id={detailsId}
          data-testid={`issue-details-${issue.id}`}
          className="mt-2 min-w-0 space-y-2 border-t border-[var(--theme-border)] pt-2"
        >
          <IssueCreator
            creators={issueCreatorsByIssueId.get(issue.id) ?? []}
            fallbackCreators={seriesCreatorCredits}
          />
          {rowTags && (
            <IssueTagRowChips
              data={rowTags}
              issueNumber={issue.issue_number}
            />
          )}
          <div className="flex min-w-0 flex-wrap items-center gap-2">
            <button
              type="button"
              onClick={() =>
                setTagEditorIssue({
                  id: issue.id,
                  issue_number: issue.issue_number,
                })
              }
              aria-label={`Edit tags for issue #${issue.issue_number}`}
              title={`Edit tags for issue #${issue.issue_number}`}
              className="action-quiet min-h-11 rounded-lg px-3 text-xs font-bold sm:min-h-9"
            >
              Edit tags
            </button>
            <CblComicFinder
              issueId={issue.id}
              comicLabel={`${thread.title} #${issue.issue_number}`}
              backTo={`/thread/${thread.id}`}
              backLabel="Series"
              testIdPrefix={`cbl-comic-${issue.id}`}
            />
          </div>
        </div>
      )}
    </div>
  )
}
