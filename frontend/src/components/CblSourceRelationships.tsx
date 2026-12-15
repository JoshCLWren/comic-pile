import { Link } from 'react-router-dom'
import { useCblSourceRelationships } from '../hooks/useCblSourceRelationships'
import {
  evidenceLabel,
  linkStatusLabel,
  relationshipClass,
  relationshipLabel,
} from '../utils/cblSourceRelationships'

/**
 * The reader's existing Reading Lists related to one shared CBL source (#6946).
 *
 * Each row links by the participation's stable reading list ID — the same ID
 * the shared-definition discovery uses for "Open my list" — never by matching
 * a display name. A failed check stays auxiliary: it explains itself and
 * offers a retry without blocking the source detail or its adoption preview.
 */
export function CblSourceRelationships({ sourceId }: { sourceId: number }) {
  const query = useCblSourceRelationships(sourceId)
  const relationships = query.data?.relationships ?? []

  return (
    <section
      aria-label="Your existing lists related to this source"
      className="space-y-2 border-t border-[var(--theme-border)] pt-3"
      data-testid="cbl-source-relationships"
    >
      <h3 className="text-sm font-bold text-[var(--theme-text-primary)]">Your existing lists</h3>
      {query.isPending && (
        <p role="status" className="text-sm text-[var(--theme-text-muted)]">
          Checking your existing lists…
        </p>
      )}
      {query.isError && (
        <div className="flex flex-wrap items-center gap-2 text-xs text-[var(--theme-text-muted)]">
          <span>Could not check your existing lists for this source right now.</span>
          <button
            type="button"
            onClick={() => void query.refetch()}
            className="min-h-9 rounded-lg border border-[var(--theme-border)] px-3 font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)]"
          >
            Retry
          </button>
        </div>
      )}
      {query.isSuccess && relationships.length === 0 && (
        <p className="text-sm text-[var(--theme-text-muted)]">
          No existing list matches, overlaps or is linked to this source.
        </p>
      )}
      {query.isSuccess && relationships.length > 0 && (
        <ul className="space-y-2">
          {relationships.map((relationship) => {
            const linkStatus = linkStatusLabel(relationship)
            return (
              <li
                key={relationship.reading_list_id}
                className="flex flex-wrap items-baseline gap-x-2 gap-y-1"
                data-testid={`cbl-source-relationship-${relationship.reading_list_id}`}
              >
                <Link
                  to={`/reading-lists/${relationship.reading_list_id}`}
                  className="text-sm font-bold text-[var(--theme-continuity-accent)] underline underline-offset-2 hover:text-[var(--theme-text-primary)]"
                >
                  {relationship.reading_list_name || 'Your existing list'}
                </Link>
                <span className={`text-xs font-bold ${relationshipClass(relationship)}`}>
                  {relationshipLabel(relationship)}
                </span>
                <span className="text-xs text-[var(--theme-text-muted)]">
                  {evidenceLabel(relationship)}
                </span>
                {linkStatus && (
                  <span className="text-xs text-[var(--theme-text-muted)]">{linkStatus}</span>
                )}
              </li>
            )
          })}
        </ul>
      )}
    </section>
  )
}
