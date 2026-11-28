import { useMemo } from 'react'
import { Link } from 'react-router-dom'
import { readingBoundaryEditorHref } from './ReadingBoundaryExplanation'

/**
 * Authored-order vs publication-numbering explanation (#4657).
 *
 * A reader-authored Reading List order is always authoritative. When that
 * order puts a higher issue number before a lower one, the reader should be
 * told what the list does ("this list places #109 before #105") and offered
 * the existing reviewed, reversible order editor. Nothing is reordered here,
 * and no raw backend id appears in the copy.
 */
export interface AuthoredOrderEntry {
  issue_id: number
  issue_number: string
  thread_id: number
  series_name?: string
  position?: number
}

export interface AuthoredOrderConflict {
  earlier: AuthoredOrderEntry
  later: AuthoredOrderEntry
  earlierNumber: number
  laterNumber: number
  message: string
}

/** Parse a display issue number into a comparable numeric value. */
export function numericIssueNumber(value: string): number | null {
  const match = value.trim().match(/^\d+(?:\.\d+)?/)
  if (!match) return null
  const parsed = Number(match[0])
  return Number.isFinite(parsed) ? parsed : null
}

/**
 * Find adjacent authored placements where a higher number precedes a lower
 * one. Provider numbering may refine the comparison but never overrides the
 * authored sequence: the list stays exactly as the reader saved it.
 */
export function findAuthoredOrderConflicts(
  entries: readonly AuthoredOrderEntry[],
): AuthoredOrderConflict[] {
  const conflicts: AuthoredOrderConflict[] = []
  for (let index = 0; index < entries.length - 1; index += 1) {
    const earlier = entries[index]
    const later = entries[index + 1]
    const earlierNumber = numericIssueNumber(earlier.issue_number)
    const laterNumber = numericIssueNumber(later.issue_number)
    if (earlierNumber == null || laterNumber == null) continue
    if (earlierNumber <= laterNumber) continue
    conflicts.push({
      earlier,
      later,
      earlierNumber,
      laterNumber,
      message: `This list places #${earlier.issue_number} before #${later.issue_number}.`,
    })
  }
  return conflicts
}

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
          <li key={`${conflict.earlier.issue_id}-${conflict.later.issue_id}`} className="text-sm text-[var(--theme-text-primary)]">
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
