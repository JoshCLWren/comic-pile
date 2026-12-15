import { Link } from 'react-router-dom'
import { useQuery } from '@tanstack/react-query'
import {
  cblSourcesApi,
  type CBLSourceReadingListRelationship,
} from '../services/api-cbl-sources'
import { queryKeys } from '../query/queryKeys'

/** Reader-facing classification for one relationship, from the server fields only. */
function relationshipLabel(relationship: CBLSourceReadingListRelationship): string {
  switch (relationship.relationship) {
    case 'exact':
      return 'Exact match'
    case 'adaptation':
      return relationship.occurrence_status === 'reordered'
        ? 'Adaptation · reordered'
        : 'Adaptation · partial overlap'
    case 'incomplete':
      return 'Incomplete comparison'
    case 'unrelated':
      return 'No shared issues'
    default:
      return relationship.relationship
  }
}

/** Semantic role for the classification; the label above always carries the meaning. */
function relationshipClass(relationship: CBLSourceReadingListRelationship): string {
  switch (relationship.relationship) {
    case 'exact':
      return 'text-[var(--theme-success)]'
    case 'adaptation':
      return 'text-[var(--theme-continuity-accent)]'
    case 'incomplete':
      return 'text-[var(--theme-warning)]'
    default:
      return 'text-[var(--theme-text-muted)]'
  }
}

/** Ordered evidence counts the server reports, omitting zero-valued caveats. */
function evidenceLabel(relationship: CBLSourceReadingListRelationship): string {
  const parts = [`${relationship.ordered_common_occurrence_count} shared in order`]
  if (relationship.repeated_list_occurrence_count > 0) {
    parts.push(`${relationship.repeated_list_occurrence_count} repeated in your list`)
  }
  if (relationship.repeated_source_occurrence_count > 0) {
    parts.push(`${relationship.repeated_source_occurrence_count} repeated in this source`)
  }
  if (relationship.list_unresolved_occurrence_count > 0) {
    parts.push(`${relationship.list_unresolved_occurrence_count} unresolved in your list`)
  }
  if (relationship.source_unresolved_occurrence_count > 0) {
    parts.push(`${relationship.source_unresolved_occurrence_count} unresolved in this source`)
  }
  return parts.join(' · ')
}

/** Stored-link status, shown only for participations the server reports as linked. */
function linkStatusLabel(relationship: CBLSourceReadingListRelationship): string | null {
  if (!relationship.explicitly_linked) return null
  switch (relationship.source_link_status) {
    case 'linked_current_revision':
      return 'Linked to this source'
    case 'linked_revision_changed':
      return 'Linked to an earlier revision'
    default:
      return 'Explicitly linked'
  }
}

/**
 * The reader's existing Reading Lists related to one shared CBL source (#6946).
 *
 * Each row links by the participation's stable reading list ID — the same ID
 * the shared-definition discovery uses for "Open my list" — never by matching
 * a display name. A failed check stays auxiliary: it explains itself and
 * offers a retry without blocking the source detail or its adoption preview.
 */
export function CblSourceRelationships({ sourceId }: { sourceId: number }) {
  const query = useQuery({
    queryKey: queryKeys.cblSources.readingListRelationships(sourceId),
    queryFn: () => cblSourcesApi.readingListRelationships(sourceId),
    enabled: Number.isInteger(sourceId) && sourceId > 0,
    // Adoption can change the answer, so a reopened source always re-checks.
    staleTime: 0,
    retry: false,
  })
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
