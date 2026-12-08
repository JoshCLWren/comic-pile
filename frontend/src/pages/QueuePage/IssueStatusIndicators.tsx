import type { Issue } from '../../types'
import { getDependencyTooltip } from '../../utils/dependencyHelpers'

/**
 * Read/unread badge for a single issue.
 * Conveys read status without emoji glyphs; uses accessible text only.
 */
export function IssueStatusIndicators({
  issue,
  dependencies,
}: {
  issue: Issue
  dependencies?: Record<number, { incoming?: number[]; outgoing?: number[] }>
}) {
  const hasDeps =
    dependencies?.[issue.id]?.incoming?.length > 0 ||
    dependencies?.[issue.id]?.outgoing?.length > 0

  return (
    <span className="flex items-center gap-1">
      <span
        className="text-xs font-bold"
        title={`Issue #${issue.issue_number}: ${issue.status}. ${
          hasDeps ? 'Has dependencies' : 'No dependencies'}
        `>
        {issue.status === 'read' ? 'Read' : 'Unread'}
      </span>
      {hasDeps && (
        <span
          title={`Has dependencies (click for details)`}
          className="cursor-help text-[10px] opacity-70"
        >
          Has dependencies
        </span>
      )}
    </span>
  )
}