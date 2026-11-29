import { useEffect, useMemo } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { queryKeys } from '../query/queryKeys'
import { rememberIssueCover } from '../query/cacheEffects'
import { issueCardsApi, type IssueCard } from '../services/issueCardsApi'

/**
 * One bounded batch projection for the visible issue ids of a list surface
 * (#4444). Mount points call this once per list — never once per row — so
 * cover, rating, read state and mapping status come from a single keyed query.
 * Ids beyond the server bound are split into sequential 200-id chunks by the
 * service, keeping 400+ issue lists at a small bounded request count.
 *
 * @param issueIds - Visible canonical issue ids to fetch.
 * @param options.enabled - Disable the query when no rows are rendered.
 * @returns The issue-card query result for the visible ids.
 */
export function useIssueCards(issueIds: number[], options?: { enabled?: boolean; refetchOnWindowFocus?: boolean | 'always' }) {
  const normalized = useMemo(
    () => [...new Set(issueIds)].filter((id) => Number.isInteger(id) && id > 0).sort((a, b) => a - b),
    [issueIds],
  )
  const queryClient = useQueryClient()
  const cards = useQuery({
    queryKey: queryKeys.issueCards.list(normalized),
    queryFn: () => issueCardsApi.fetchCards(normalized),
    enabled: (options?.enabled ?? true) && normalized.length > 0,
    staleTime: 30_000,
    // Default false matches the client default; plan detail opts in (#5486).
    refetchOnWindowFocus: options?.refetchOnWindowFocus ?? false,
    // Preserve cached cards for matching canonical ids while an expanded batch loads.
    // Consumers index by issue_id, so old rows cannot masquerade as new issues.
    placeholderData: (previousCards) =>
      previousCards?.filter((card) => normalized.includes(card.issue_id)) ?? [],
  })
  // #6111: publish each loaded cover under its issue id so other surfaces can
  // render the same art from cache without re-requesting this exact card.
  useEffect(() => {
    for (const card of cards.data ?? []) {
      rememberIssueCover(queryClient, card.issue_id, card.cover_image_url)
    }
  }, [cards.data, queryClient])
  return cards
}

/**
 * Index a batched projection by issue id for O(1) row lookups.
 *
 * @param cards - Cards returned by the batch projection.
 * @returns A map from `issue_id` to its card.
 */
export function indexIssueCards(cards: readonly IssueCard[] | undefined): Map<number, IssueCard> {
  const indexed = new Map<number, IssueCard>()
  for (const card of cards ?? []) {
    indexed.set(card.issue_id, card)
  }
  return indexed
}
