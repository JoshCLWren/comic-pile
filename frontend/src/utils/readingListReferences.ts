import type {
  BoundaryIssue,
  ReadingBoundaryExplanation,
} from '../services/api-reading-boundaries'

/**
 * Deep links to the exact Reading List a comic membership refers to (#6629).
 *
 * The id is the canonical `custom_cbl_lists` id carried by the reading-boundary
 * projection. It is never re-derived from a list name, a source label or a
 * legacy reading-order id: duplicate titles must stay separate destinations.
 */
export interface ReadingListReference {
  listId: number
  name: string
}

/** Validate a server-supplied list id before it becomes a route segment. */
export function readingListHref(listId: number | null | undefined): string | null {
  if (typeof listId !== 'number' || !Number.isSafeInteger(listId) || listId <= 0) return null
  return `/reading-lists/${listId}`
}

/**
 * Collect the memberships of the given boundary issues.
 *
 * Deduplication is by list id, never by name, so two Reading Lists with the
 * same title remain two separate labeled links. Unroutable ids are skipped
 * rather than producing a link to a different list.
 */
export function readingListReferencesFromIssues(
  issues: readonly (BoundaryIssue | null | undefined)[],
): ReadingListReference[] {
  const seen = new Set<number>()
  const references: ReadingListReference[] = []
  for (const issue of issues) {
    for (const membership of issue?.reading_lists ?? []) {
      const listId = membership.list_id
      if (seen.has(listId) || readingListHref(listId) === null) continue
      seen.add(listId)
      references.push({ listId, name: membership.name })
    }
  }
  return references
}

/**
 * The Reading Lists referenced by the next comic and every waiting comic in a
 * canonical boundary explanation. Every surface that mounts the shared
 * explanation gets the same exact-id links without inventing a second route.
 */
export function readingListReferencesFromBoundary(
  explanation: ReadingBoundaryExplanation | null | undefined,
): ReadingListReference[] {
  if (!explanation || explanation.state === 'unavailable') return []
  const issues: (BoundaryIssue | null | undefined)[] = [
    explanation.next?.issue,
    ...(explanation.blockers ?? []).flatMap((blocker) => blocker.waiting_on ?? []),
  ]
  return readingListReferencesFromIssues(issues)
}
