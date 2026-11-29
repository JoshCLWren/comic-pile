import { useMemo } from 'react'
import { Link } from 'react-router-dom'
import { readingBoundaryEditorHref } from '../utils/boundaryEditorRoutes'
import { findAuthoredOrderConflicts, type AuthoredOrderEntry } from '../utils/authoredOrder'

interface Props {
  entries: readonly AuthoredOrderEntry[]
  listId?: number | null
  threadId?: number
}

export function AuthoredOrderExplanation({ entries, listId, threadId }: Props) {
  const conflicts = useMemo(() => findAuthoredOrderConflicts(entries), [entries])
  if (conflicts.length === 0) return null
  const editorHref = listId && listId > 0
    ? readingBoundaryEditorHref({
        kind: 'reading_list',
        label: 'Review reading order',
        list_id: listId,
        thread_id: threadId ?? conflicts[0].later.thread_id,
        issue_id: conflicts[0].later.issue_id,
      })
    : null
  return (
    <section
      aria-labelledby="authored-order-heading"
      data-testid="authored-order-conflict"
      className="rounded-xl border border-[var(--theme-warning)]/40 bg-[var(--theme-warning)]/10 p-3"
    >
      <h3 id="authored-order-heading" className="text-sm font-bold text-[var(--theme-warning)]">
        Order differs from publication numbering
      </h3>
      <ul className="mt-2 space-y-1" aria-label="Numbering conflicts">
        {conflicts.slice(0, 4).map((conflict) => (
          <li
            key={`${conflict.earlier.issue_id}-${conflict.later.issue_id}`}
            data-testid="authored-order-conflict-message"
            className="text-sm text-[var(--theme-text-primary)]"
          >
            <span className="font-semibold">{conflict.earlier.series_name ?? 'This series'}</span>{' '}
            {conflict.message}
          </li>
        ))}
        {conflicts.length > 4 && (
          <li className="text-xs text-[var(--theme-text-muted)]">
            +{conflicts.length - 4} more numbering differences in this list.
          </li>
        )}
      </ul>
      <p className="mt-2 text-xs text-[var(--theme-text-muted)]">
        Your authored order stays authoritative. Review any correction before it is saved, and undo it from the editor if it is not right.
      </p>
      {editorHref && (
        <Link
          to={editorHref}
          data-testid="recovery-review-reading-order"
          className="mt-2 inline-block min-h-11 text-sm font-bold text-[var(--theme-continuity-accent)] underline"
        >
          Review reading order
        </Link>
      )}
    </section>
  )
}

export default AuthoredOrderExplanation
