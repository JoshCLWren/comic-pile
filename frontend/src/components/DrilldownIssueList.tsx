import { Link } from 'react-router-dom'
import { threadIssueRoutePath } from '../utils/threadRoutes'
import type { CreatorMetricIssue } from '../types/index'
import CompactIssueCardTrigger from './CompactIssueCardTrigger'
import { useIssueCards, indexIssueCards } from '../hooks/useIssueCards'

interface DrilldownIssueListProps {
  issues: CreatorMetricIssue[]
}

export function DrilldownIssueList({ issues }: DrilldownIssueListProps) {
  const cards = useIssueCards(issues.map((issue) => issue.issue_id))
  const cardsByIssue = indexIssueCards(cards.data)
  if (issues.length === 0) {
    return (
      <div className="surface-panel rounded-xl p-6 border text-center" style={{ borderColor: 'var(--theme-border)' }}>
        <p className="text-sm" style={{ color: 'var(--theme-text-muted)' }}>
          No issues found for this metric.
        </p>
      </div>
    )
  }

  return (
    <div className="space-y-2">
      {issues.map((issue) => (
        <div
          key={issue.issue_id}
          className="surface-panel rounded-lg p-3 border flex items-start gap-3"
          style={{ borderColor: 'var(--theme-border)' }}
        >
          <div className="flex-shrink-0">
            <div
              className={`w-2 h-2 rounded-full mt-2 ${
                issue.status === 'read' ? 'bg-[var(--theme-success)]' : 'bg-[var(--theme-text-dim)]'
              }`}
            />
          </div>
          
          <div className="flex-1 min-w-0">
            <CompactIssueCardTrigger
              issueId={issue.issue_id}
              card={cardsByIssue.get(issue.issue_id)}
              threadTitle={issue.thread_title}
              issueNumber={issue.issue_number}
              status={issue.status === 'read' ? 'read' : 'unread'}
              rating={issue.effective_rating}
            />
            <Link
              to={threadIssueRoutePath(issue.thread_id, issue.issue_id)}
              className="text-xs underline text-[var(--theme-text-muted)]"
            >Open issue</Link>
            
            <div className="mt-2 flex flex-wrap gap-2">
              <span
                className={`inline-flex items-center px-2 py-0.5 rounded text-xs font-medium ${
                  issue.status === 'read'
                    ? 'bg-[var(--theme-success)]/10 text-[var(--theme-success)]'
                    : 'bg-[var(--theme-bg-panel)] text-[var(--theme-text-muted)]'
                }`}
              >
                {issue.status === 'read' ? 'Read' : 'Unread'}
              </span>
              
              {issue.effective_rating && (
                <span
                  className="inline-flex items-center px-2 py-0.5 rounded text-xs font-medium"
                  style={{
                    backgroundColor: 'var(--theme-personal-accent)',
                    color: 'var(--theme-primary-action-text)',
                  }}
                >
                  {issue.effective_rating} / 5
                </span>
              )}
              
              {issue.creator_roles.length > 0 && (
                <span className="inline-flex items-center px-2 py-0.5 rounded text-xs font-medium"
                  style={{
                    backgroundColor: 'var(--theme-bg-panel)',
                    color: 'var(--theme-text-primary)',
                    borderColor: 'var(--theme-border)',
                    borderWidth: '1px',
                    borderStyle: 'solid',
                  }}
                >
                  {issue.creator_roles.join(', ')}
                </span>
              )}
              
              {issue.exclusion_reason && (
                <span
                  className="inline-flex items-center px-2 py-0.5 rounded text-xs font-medium"
                  style={{
                    backgroundColor: 'var(--theme-warning)',
                    color: 'var(--theme-primary-action-text)',
                  }}
                >
                  {issue.exclusion_reason}
                </span>
              )}
            </div>
            
            {issue.effective_rating_source && (
              <div className="mt-2 text-xs" style={{ color: 'var(--theme-text-dim)' }}>
                Rating source: {issue.effective_rating_source}
                {issue.effective_rating_timestamp && (
                  <span className="ml-2">
                    {new Date(issue.effective_rating_timestamp).toLocaleDateString()}
                  </span>
                )}
              </div>
            )}
          </div>
        </div>
      ))}
    </div>
  )
}