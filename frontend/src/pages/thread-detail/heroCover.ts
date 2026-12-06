type IssueLike = { id: number }
type CardLike = { cover_image_url?: string | null }

export function getHeroFallbackIssueIds(params: {
  issuesExpanded: boolean
  noNextIssue: boolean
  issuesError: boolean
  issues: IssueLike[]
}): number[] {
  const { issuesExpanded, noNextIssue, issuesError, issues } = params
  return !issuesExpanded && noNextIssue && !issuesError ? issues.map((issue) => issue.id) : []
}

export function getHeroIssueCardIds(params: {
  nextBoundaryIssueId: number | null
  visibleCardIds: number[]
  heroFallbackIssueIds: number[]
}): number[] {
  const { nextBoundaryIssueId, visibleCardIds, heroFallbackIssueIds } = params
  return nextBoundaryIssueId != null
    ? [nextBoundaryIssueId, ...visibleCardIds]
    : [...visibleCardIds, ...heroFallbackIssueIds]
}

export function getHeroCoverImageUrl(params: {
  nextBoundaryIssueId: number | null
  noNextIssue: boolean
  issues: IssueLike[]
  cardsByIssue: Map<number, CardLike>
}): string | null {
  const { nextBoundaryIssueId, noNextIssue, issues, cardsByIssue } = params
  if (nextBoundaryIssueId != null) {
    return cardsByIssue.get(nextBoundaryIssueId)?.cover_image_url ?? null
  }
  if (!noNextIssue) return null
  return (
    issues
      .map((issue) => cardsByIssue.get(issue.id)?.cover_image_url ?? null)
      .find((url): url is string => Boolean(url)) ?? null
  )
}
