import { CheckCircleIcon, CircleIcon, LinkIcon } from '@heroicons/react/24/outline'
import type { Issue, IssueDependenciesResponse } from '../../types'
import Tooltip from '../../components/Tooltip'
import { getDependencyTooltip } from '../../utils/dependencyHelpers'

/**
 * Read-state indicator for a single issue.
 *
 * The state is carried by a Heroicon plus text (visible where the row has room, screen-reader
 * only inside the compact queue pills), never by an emoji glyph, so the queue reads the same on
 * every platform and the state survives an accessible-name query.
 */
export function IssueReadStatusIndicator({
  status,
  showText = false,
  className = '',
}: {
  status: Issue['status']
  /** Render the state word beside the icon instead of only for screen readers. */
  showText?: boolean
  className?: string
}) {
  const isRead = status === 'read'
  const StatusIcon = isRead ? CheckCircleIcon : CircleIcon
  const label = isRead ? 'Read' : 'Unread'

  return (
    <span className={`inline-flex items-center gap-1 ${className}`.trim()}>
      <StatusIcon className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
      {showText ? <span>{label}</span> : <span className="sr-only">{label}</span>}
    </span>
  )
}

/**
 * Dependency indicator for a single issue.
 *
 * Renders nothing when the issue has no dependencies. The chain glyph is now a Heroicon and the
 * dependency state is announced through the control's accessible name.
 */
export function IssueDependencyIndicator({
  issueNumber,
  dependency,
  onSelect,
}: {
  issueNumber: string
  dependency: IssueDependenciesResponse | undefined
  onSelect: () => void
}) {
  const tooltipContent = getDependencyTooltip(dependency)
  if (!tooltipContent) return null

  return (
    <Tooltip content={tooltipContent}>
      <button
        type="button"
        className="dependency-indicator flex min-h-[36px] md:min-h-[44px] min-w-[28px] md:min-w-[44px] items-center justify-center px-1 text-[var(--theme-text-muted)] hover:text-[var(--theme-text-primary)] cursor-help"
        onClick={(event) => {
          event.stopPropagation()
          onSelect()
        }}
        title="Has dependencies (click for details)"
        aria-label={`View dependencies for issue #${issueNumber}`}
      >
        <LinkIcon className="h-4 w-4" aria-hidden="true" />
      </button>
    </Tooltip>
  )
}
