import type { Issue } from '../../types'

/**
 * Read/unread badge for a single issue.
 * Conveys read status without emoji glyphs; uses accessible text only.
 */
export function IssueStatusIndicators({
  issue,
  dependencies,
}: {
  issue: Issue
  dependencies?: Record<number, { incoming?: number[]; outgoing?: number }>
}) {
  const issueDeps = dependencies?.[issue.id]
  const hasDeps =
    issueDeps != null && (issueDeps.incoming?.length > 0 || issueDeps.outgoing?.length > 0)

  const readTitle = `Issue #${issue.issue_number}: ${issue.status}. ${
    hasDeps ? 'Has dependencies' : 'No dependencies'
  }`

  return (
    <span className="flex items-center gap-1">
      <span className="text-xs font-bold" title={readTitle}>
        {issue.status === 'read' ? 'Read' : 'Unread'}
      </span>
      {hasDeps && (
        <span
          title="Has dependencies (click for details)"
          className="cursor-help text-[10px] opacity-70"
        >
          Has dependencies
        </span>
      )}
    </span>
  )
}