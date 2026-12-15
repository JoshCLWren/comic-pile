import type { CBLSourceReadingListRelationship } from '../services/api-cbl-sources'

/**
 * The only relationship that may claim an exact match: the server must report
 * both the exact classification and the exact occurrence order. Equal counts,
 * a reordered adaptation, or an incomplete comparison never qualify because
 * an unresolved occurrence cannot certify the ordered sequence (#6947).
 */
export function exactReadingListMatch(
  relationships: readonly CBLSourceReadingListRelationship[],
): CBLSourceReadingListRelationship | null {
  return (
    relationships.find(
      (relationship) =>
        relationship.relationship === 'exact' && relationship.occurrence_status === 'exact',
    ) ?? null
  )
}

/**
 * The first non-exact relationship a reader should review before adding a
 * duplicate. Exact matches have their own Open action, and an unrelated
 * list is only reported when the server stored an explicit link.
 */
export function reviewableReadingListMatch(
  relationships: readonly CBLSourceReadingListRelationship[],
): CBLSourceReadingListRelationship | null {
  return (
    relationships.find(
      (relationship) =>
        relationship.relationship === 'adaptation' || relationship.relationship === 'incomplete',
    ) ?? null
  )
}

/** Reader-facing classification for one relationship, from the server fields only. */
export function relationshipLabel(relationship: CBLSourceReadingListRelationship): string {
  switch (relationship.relationship) {
    case 'exact':
      return 'Exact match'
    case 'adaptation':
      return relationship.occurrence_status === 'reordered'
        ? 'Adaptation · same issues, different order'
        : 'Adaptation · partial overlap'
    case 'incomplete':
      return 'Incomplete comparison'
    case 'unrelated':
      return 'No shared issues'
    default:
      return relationship.relationship
  }
}

/** Semantic role for the classification; the label always carries the meaning. */
export function relationshipClass(relationship: CBLSourceReadingListRelationship): string {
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

/**
 * Ordered evidence the server reports: the shared subsequence, whether its
 * relative order agrees with the source, each side's unmatched occurrences,
 * and the repeated/unresolved caveats. Zero-valued parts are omitted.
 */
export function evidenceLabel(relationship: CBLSourceReadingListRelationship): string {
  const parts: string[] = []
  const shared = relationship.ordered_common_occurrence_count
  if (relationship.occurrence_status === 'reordered') {
    parts.push(`${shared} shared, order differs`)
  } else if (relationship.occurrence_status === 'incomplete') {
    parts.push(`${shared} shared in order · comparison incomplete`)
  } else {
    parts.push(`${shared} shared in order`)
  }
  if (relationship.list_only_occurrence_count > 0) {
    parts.push(`${relationship.list_only_occurrence_count} list-only`)
  }
  if (relationship.source_only_occurrence_count > 0) {
    parts.push(`${relationship.source_only_occurrence_count} source-only`)
  }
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
export function linkStatusLabel(relationship: CBLSourceReadingListRelationship): string | null {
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
