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

/** Count phrase with the right singular or plural noun. */
function countPhrase(count: number, singular: string, plural: string): string {
  return `${count} ${count === 1 ? singular : plural}`
}

/** Describe the unmatched issues on both sides in plain language. */
function differenceLine(relationship: CBLSourceReadingListRelationship): string | null {
  const listOnly = relationship.list_only_occurrence_count
  const sourceOnly = relationship.source_only_occurrence_count
  const parts: string[] = []
  if (listOnly > 0) {
    parts.push(
      `${countPhrase(listOnly, 'issue', 'issues')} in your list ${listOnly === 1 ? 'is' : 'are'} not in this source`,
    )
  }
  if (sourceOnly > 0) {
    parts.push(
      `${countPhrase(sourceOnly, 'issue', 'issues')} in this source ${sourceOnly === 1 ? 'is' : 'are'} not in your list`,
    )
  }
  return parts.length > 0 ? `${parts.join(', and ')}.` : null
}

/**
 * Plain-language consequences and conflicts for one non-exact relationship.
 *
 * Explains the shared and unmatched issues without technical identifiers, and
 * says what adding a separate list leaves alone so a partial or reordered
 * adaptation is never presented as an automatic replacement.
 */
export function relationshipConsequenceLines(
  relationship: CBLSourceReadingListRelationship,
): string[] {
  const lines: string[] = []
  const shared = relationship.ordered_common_occurrence_count
  if (relationship.relationship === 'adaptation') {
    const differences = differenceLine(relationship)
    if (relationship.occurrence_status === 'reordered') {
      lines.push(
        differences
          ? `This source shares ${countPhrase(shared, 'issue', 'issues')} with your list, but in a different order.`
          : 'This source has the same issues as your list, but in a different order.',
      )
    } else {
      lines.push(
        `This source shares ${countPhrase(shared, 'issue', 'issues')} with your list in the same order.`,
      )
    }
    if (differences) lines.push(differences)
  } else if (relationship.relationship === 'incomplete') {
    const unresolved: string[] = []
    if (relationship.list_unresolved_occurrence_count > 0) {
      unresolved.push(`${countPhrase(relationship.list_unresolved_occurrence_count, 'issue', 'issues')} in your list`)
    }
    if (relationship.source_unresolved_occurrence_count > 0) {
      unresolved.push(`${countPhrase(relationship.source_unresolved_occurrence_count, 'issue', 'issues')} in this source`)
    }
    if (unresolved.length > 0) {
      lines.push(
        `Some issues could not be matched (${unresolved.join(' and ')}), so this source may share more issues with your list than the counts show.`,
      )
    } else {
      lines.push(
        'Some issues could not be compared, so this source may share more issues with your list than the counts show.',
      )
    }
  }
  if (relationship.relationship === 'adaptation') {
    const unresolved: string[] = []
    if (relationship.list_unresolved_occurrence_count > 0) {
      unresolved.push(`${countPhrase(relationship.list_unresolved_occurrence_count, 'issue', 'issues')} in your list`)
    }
    if (relationship.source_unresolved_occurrence_count > 0) {
      unresolved.push(`${countPhrase(relationship.source_unresolved_occurrence_count, 'issue', 'issues')} in this source`)
    }
    if (unresolved.length > 0) {
      lines.push(
        `Some issues are unresolved (${unresolved.join(' and ')}), so the comparison may be incomplete.`,
      )
    }
  }
  if (relationship.repeated_source_occurrence_count > 0) {
    lines.push(
      `This source lists ${countPhrase(relationship.repeated_source_occurrence_count, 'issue', 'issues')} more than once.`,
    )
  }
  if (relationship.repeated_list_occurrence_count > 0) {
    lines.push(
      `Your list includes ${countPhrase(relationship.repeated_list_occurrence_count, 'repeated issue', 'repeated issues')}.`,
    )
  }
  if (
    relationship.explicitly_linked
    && relationship.source_link_status === 'linked_revision_changed'
  ) {
    lines.push('Your list is linked to an earlier revision of this source.')
  }
  if (relationship.relationship === 'adaptation' || relationship.relationship === 'incomplete') {
    lines.push(
      'Adding this source here makes a separate new Reading List. Your existing list, its order, waits, skips and manual additions stay as they are.',
    )
  }
  return lines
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
