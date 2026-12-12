import { Link } from 'react-router-dom'
import {
  readingListHref,
  type ReadingListReference,
} from '../utils/readingListReferences'

interface Props {
  references: readonly ReadingListReference[]
  /** Accessible name for the group of exact-list links. */
  label?: string
  /** Optional lead-in copy; the list names themselves remain the link labels. */
  heading?: string
}

/**
 * One labeled link per Reading List membership (#6629).
 *
 * Every link follows the referenced list id directly. Names are informational
 * labels only: duplicate titles keep separate links because deduplication is
 * keyed by id, and a stale or unauthorized id is handled by the destination
 * route rather than silently resolving to a different list. Navigation is a
 * plain Link, so Queue filters, Roll's pending offer and reading state are
 * untouched and browser Back/Forward keeps working normally.
 */
export function ReadingListReferenceLinks({
  references,
  label = 'Reading orders',
  heading,
}: Props) {
  const links = references.flatMap((reference) => {
    const href = readingListHref(reference.listId)
    return href ? [{ ...reference, href }] : []
  })
  if (links.length === 0) return null

  return (
    <div className="min-w-0 space-y-1" data-testid="reading-order-references">
      {heading && (
        <p className="text-[11px] font-semibold text-[var(--theme-text-muted)]">{heading}</p>
      )}
      <ul className="flex min-w-0 flex-wrap gap-x-3 gap-y-1" aria-label={label}>
        {links.map((link) => (
          <li key={link.listId} className="min-w-0">
            <Link
              to={link.href}
              data-testid="reading-order-reference-link"
              data-list-id={link.listId}
              className="inline-flex min-h-11 items-center break-words text-xs font-bold text-[var(--theme-continuity-accent)] underline decoration-dotted underline-offset-2 hover:text-[var(--theme-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
            >
              {link.name}
            </Link>
          </li>
        ))}
      </ul>
    </div>
  )
}

export default ReadingListReferenceLinks
