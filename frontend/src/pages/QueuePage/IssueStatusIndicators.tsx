import { BookOpenIcon, CheckCircleIcon, LinkIcon } from '@heroicons/react/24/outline'
import Tooltip from '../../components/Tooltip'
import type { IssueReadStatus } from './IssueToggleList.api'

export function IssueReadStatusIndicator({
  status,
  showLabel = false,
}: {
  status: IssueReadStatus
  showLabel?: boolean
}) {
  const Icon = status === 'read' ? CheckCircleIcon : BookOpenIcon
  const label = status === 'read' ? 'Read' : 'Unread'

  return (
    <span className="inline-flex items-center gap-1">
      <Icon className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
      <span className={showLabel ? undefined : 'sr-only'}>{label}</span>
    </span>
  )
}

export function IssueDependencyIndicator({
  issueNumber,
  tooltipContent,
  onOpen,
}: {
  issueNumber: string
  tooltipContent: string
  onOpen: () => void
}) {
  return (
    <Tooltip content={tooltipContent}>
      <button
        type="button"
        className="dependency-indicator min-h-[36px] md:min-h-[44px] min-w-[28px] md:min-w-[44px] px-1 flex items-center justify-center text-[var(--theme-text-muted)] hover:text-[var(--theme-text-primary)] cursor-help transition-colors"
        onClick={(event) => {
          event.stopPropagation()
          onOpen()
        }}
        title="Has dependencies (click for details)"
        aria-label={`View dependencies for issue #${issueNumber}`}
      >
        <LinkIcon className="h-4 w-4" aria-hidden="true" />
        <span className="sr-only">Dependencies</span>
      </button>
    </Tooltip>
  )
}
