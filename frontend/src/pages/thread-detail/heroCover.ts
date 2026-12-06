import type { IssueCard } from '../../services/issueCardsApi'

/**
 * Batched issue-card IDs for the header and issue rows. The canonical next
 * issue stays first when one exists so the collapsed Next panel keeps its card;
 * otherwise the visible rows and the header's cover-fallback issues share the
 * same bounded batch.
 */
export function selectIssueCardIds(
  nextBoundaryIssueId: number | null,
  visibleIssueIds: readonly number[],
  fallbackIssueIds: readonly number[],
): number[] {
  if (nextBoundaryIssueId != null) {
    return [nextBoundaryIssueId, ...visibleIssueIds]
  }
  return [...visibleIssueIds, ...fallbackIssueIds]
}

/**
 * Cover URL for the series hero. The reading boundary's next unread issue wins;
 * when the series has no next issue (#6209), fall back to the first loaded
 * issue with a resolvable cover. Returns null only when no such cover exists.
 */
export function selectHeroCoverImageUrl(
  nextBoundaryIssueId: number | null,
  fallbackIssueIds: readonly number[],
  cardsByIssue: ReadonlyMap<number, IssueCard>,
  useFallback: boolean,
): string | null {
  if (nextBoundaryIssueId != null) {
    return cardsByIssue.get(nextBoundaryIssueId)?.cover_image_url ?? null
  }
  if (!useFallback) return null
  return (
    fallbackIssueIds
      .map((issueId) => cardsByIssue.get(issueId)?.cover_image_url ?? null)
      .find((url): url is string => Boolean(url)) ?? null
  )
}
