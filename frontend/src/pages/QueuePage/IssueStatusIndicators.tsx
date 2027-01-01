import { BookOpenIcon, CheckCircleIcon, LinkIcon } from '@heroicons/react/24/outline'
import type { Issue, IssueDependenciesResponse } from '../../types'
import { getDependencyTooltip } from '../../utils/dependencyHelpers'
import Tooltip from '../../components/Tooltip'

/**
 * Read/unread state as an icon plus text, never color or emoji alone.
 * Control surfaces that already provide an accessible state name may request
 * the icon alone so the same state is not repeated as visible text (#8278).
 */
export function IssueReadState({ issue, showLabel = true }: { issue: Issue; showLabel?: boolean }) {
  const isRead = issue.status === 'read'
  const Icon = isRead ? CheckCircleIcon : BookOpenIcon

  return (
    <span className="inline-flex items-center gap-1 text-[10px] text-[var(--theme-text-muted)]">
      <Icon className="h-3.5 w-3.5" aria-hidden="true" />
      {showLabel && (isRead ? 'Read' : 'Unread')}
    </span>
  )
}

/** Dependency indicator that opens the issue's dependency details. */
export function IssueDependencyIndicator({
  issue,
  dependencies,
  onViewDependencies,
}: {
  issue: Issue
  dependencies?: IssueDependenciesResponse
  onViewDependencies: () => void
}) {
  const tooltipContent = getDependencyTooltip(dependencies)
  if (!tooltipContent) return null

  return (
    <Tooltip content={tooltipContent}>
      <button
        type="button"
        onClick={(event) => {
          event.stopPropagation()
          onViewDependencies()
        }}
        className="min-h-[36px] min-w-[28px] md:min-h-[44px] md:min-w-[44px] px-1 text-[var(--theme-continuity-accent)] hover:text-[var(--theme-text-primary)] cursor-help"
        title="Has comics to read first (click for details)"
        aria-label={`View comics to read first for issue #${issue.issue_number}`}
      >
        <LinkIcon className="h-3.5 w-3.5" aria-hidden="true" />
      </button>
    </Tooltip>
  )
}
