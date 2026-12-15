import { Link } from 'react-router-dom'
import type { CBLSourceReadingListRelationship } from '../services/api-cbl-sources'
import {
  evidenceLabel,
  relationshipClass,
  relationshipLabel,
  reviewableReadingListMatch,
} from '../utils/cblSourceRelationships'

interface CblAdoptionRelationshipsProps {
  relationships: readonly CBLSourceReadingListRelationship[]
  /** The locally linked owned list, when this source was already committed. */
  ownedListId: number | null
}

/**
 * Read-only relationship evidence beside the adoption decision (#6947).
 *
 * An exact match is handled by the primary Open action, so this notice covers
 * the reviewable remainder: a partial or reordered adaptation, or an
 * incomplete comparison. It links to the existing participation by stable ID
 * and never links, replaces or starts an adoption by itself.
 */
export function CblAdoptionRelationships({
  relationships,
  ownedListId,
}: CblAdoptionRelationshipsProps) {
  const related = reviewableReadingListMatch(relationships)
  if (!related || related.reading_list_id === ownedListId) return null
  const name = related.reading_list_name || `Reading List #${related.reading_list_id}`
  return (
    <section
      aria-label="Related existing Reading List"
      className="space-y-1 rounded-xl border border-[var(--theme-border)] p-3"
      data-testid="cbl-adoption-relationships"
    >
      <h3 className="text-sm font-bold text-[var(--theme-text-primary)]">
        Your existing list “{name}”
      </h3>
      <p className="flex flex-wrap items-baseline gap-x-2 gap-y-1 text-xs">
        <span className={`font-bold ${relationshipClass(related)}`}>
          {relationshipLabel(related)}
        </span>
        <span className="text-[var(--theme-text-muted)]">{evidenceLabel(related)}</span>
      </p>
      {related.relationship === 'incomplete' && (
        <p className="text-xs text-[var(--theme-warning)]">
          This comparison is not an exact match, so ComicPile will not treat it as one.
        </p>
      )}
      <p className="text-xs text-[var(--theme-text-muted)]">
        Nothing is linked or replaced automatically. Review the list's existing update or
        replace flow before adding a duplicate.
      </p>
      <Link
        to={`/reading-lists/${related.reading_list_id}`}
        className="inline-flex min-h-9 items-center text-xs font-bold text-[var(--theme-continuity-accent)] underline underline-offset-2 hover:text-[var(--theme-text-primary)]"
      >
        Review Reading List #{related.reading_list_id}
      </Link>
    </section>
  )
}
