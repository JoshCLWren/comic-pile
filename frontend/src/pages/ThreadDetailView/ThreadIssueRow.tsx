import CompactIssueCardTrigger from '../../components/CompactIssueCardTrigger'
import { CblComicFinder } from '../../components/CblSourceFinder'
import { IssueTagRowChips } from '../../components/Tags/IssueTagRowChips'
import type { ThreadIssuesPanelRowProps } from './ThreadIssuesPanel'
import { IssueCreator } from './IssueCreator'

interface ThreadIssueRowProps extends ThreadIssuesPanelRowProps {
  issue: ThreadIssuesPanelRowProps['issues'][number]
  rowTags: ReturnType<ThreadIssuesPanelRowProps['rowTagsByIssueId']['get']>
}

/** One issue row of the thread detail page, with its tags, creators, and card. */
export function ThreadIssueRow({
  issue, rowTags, thread, deepLinkedIssueId, setDeepLinkedIssueId, bulkSelectMode, selectedIssueIds,
  handleToggleIssueSelection, issueCreatorsByIssueId, seriesCreatorCredits, setTagEditorIssue, cardsByIssue,
  issuesQuery,
}: ThreadIssueRowProps) {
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
      className={`space-y-1.5 p-2 rounded-lg border ${
        issue.status === 'read'
          ? 'bg-[var(--theme-success)]/10 border-[var(--theme-success)]/20'
          : 'bg-[var(--theme-bg-hover)] border-[var(--theme-border)]'
      }${deepLinkedIssueId === issue.id ? ' issue-deep-link-target' : ''}`}
    >
      <div className="flex items-center justify-between gap-3">
        <span className="flex min-w-0 items-center gap-2">
          {bulkSelectMode && (
            <input
              type="checkbox"
              checked={selectedIssueIds.has(issue.id)}
              onChange={() => handleToggleIssueSelection(issue.id)}
              aria-label={`Select issue #${issue.issue_number}`}
              className="h-4 w-4 shrink-0 accent-[var(--theme-comic-accent)]"
            />
          )}
          <span className="text-sm font-medium text-[var(--theme-text-primary)]">
            #{issue.issue_number}
          </span>
          <IssueCreator
            creators={issueCreatorsByIssueId.get(issue.id) ?? []}
            fallbackCreators={seriesCreatorCredits}
          />
        </span>
        <div className="flex items-center gap-3">
          <CblComicFinder
            issueId={issue.id}
            comicLabel={`${thread.title} #${issue.issue_number}`}
            backTo={`/thread/${thread.id}`}
            backLabel="Series"
            testIdPrefix={`cbl-comic-${issue.id}`}
          />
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
            className="action-quiet min-h-9 rounded-lg px-3 text-xs font-bold"
          >
            Tags
          </button>
          <span className="text-xs font-black uppercase tracking-widest">
            {issue.status === 'read' ? (
              <span className="text-[var(--theme-success)]">Read</span>
            ) : (
              <span className="text-[var(--theme-text-dim)]">Unread</span>
            )}
          </span>

        </div>
      </div>
      {rowTags && (
        <IssueTagRowChips
          data={rowTags}
          issueNumber={issue.issue_number}
        />
      )}
      <CompactIssueCardTrigger
        issueId={issue.id}
        card={cardsByIssue.get(issue.id)}
        threadTitle={thread.title}
        issueNumber={issue.issue_number}
        status={issue.status === 'read' ? 'read' : 'unread'}
        onMutated={() => { void issuesQuery.refetch() }}
      />
    </div>
  )
}
