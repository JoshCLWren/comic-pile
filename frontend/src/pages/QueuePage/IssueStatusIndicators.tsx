import { CheckCircleIcon, LinkIcon } from '@heroicons/react/24/outline'
import type { Issue } from '../../types'

export function IssueStatusBadge({
  status,
  hideLabel = false,
}: {
  status: Issue['status']
  hideLabel?: boolean
}) {
  const read = status === 'read'
  return (
    <span className="inline-flex items-center gap-1.5 text-[10px] text-[var(--theme-text-muted)]">
      {read ? (
        <CheckCircleIcon className="h-4 w-4 text-[var(--theme-success)]" aria-hidden="true" />
      ) : (
        <span
          className="inline-block h-3.5 w-3.5 rounded-full border border-[var(--theme-border)]"
          aria-hidden="true"
        />
      )}
      <span className={hideLabel ? 'sr-only' : undefined}>{read ? 'Read' : 'Unread'}</span>
    </span>
  )
}

export function DependencyIndicatorIcon() {
  return <LinkIcon className="h-4 w-4" aria-hidden="true" />
}
