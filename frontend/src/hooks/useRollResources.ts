import { useEffect } from 'react'
import { keepPreviousData, useQuery, useQueryClient } from '@tanstack/react-query'
import { queryKeys } from '../query/queryKeys'
import { rememberIssueCover } from '../query/cacheEffects'
import {
  rollResourcesApi,
  type RollResourcesApi,
} from '../services/rollResourcesApi'

/**
 * Current logical die, ladder and last roll from the scoped native resource.
 * Additive production caller for `GET /v2/roll/die-state`; existing bootstrap
 * reads remain authoritative until Roll migrates surfaces.
 *
 * @param api - Roll resources transport, injectable in tests.
 */
export function useRollDieState(api: RollResourcesApi = rollResourcesApi) {
  return useQuery({
    queryKey: queryKeys.roll.dieState(),
    queryFn: () => api.dieState(),
  })
}

/**
 * Ordered eligible issue identifiers for the current die, with browser-owned
 * temporary snoozes applied exactly as the offer does.
 *
 * @param snoozedThreadIds - Temporary snoozed thread ids, argument, not a URL string.
 * @param api - Roll resources transport, injectable in tests.
 */
export function useRollEligibleIssueIds(
  snoozedThreadIds: readonly number[] = [],
  api: RollResourcesApi = rollResourcesApi,
) {
  return useQuery({
    queryKey: queryKeys.roll.eligibleIssueIds(snoozedThreadIds),
    queryFn: () => api.eligibleIssueIds(snoozedThreadIds),
    // Snoozing or unsnoozing changes the browser snooze list, so the key moves
    // to an entry with no data yet. Without the previous read as a placeholder
    // the Roll page drops back to its full-page loader, which looks like a page
    // refresh (#6778). The committed-pool projection still ignores this
    // placeholder until the new read lands, so no stale faces render.
    placeholderData: keepPreviousData,
  })
}

/**
 * Bounded batch of visible issue cards, in first-request order.
 *
 * @param issueIds - Visible issue identifiers for one bounded batch.
 * @param api - Roll resources transport, injectable in tests.
 */
export function useRollIssueCards(
  issueIds: readonly number[],
  api: RollResourcesApi = rollResourcesApi,
) {
  const queryClient = useQueryClient()
  const cards = useQuery({
    queryKey: queryKeys.roll.issueCards(issueIds),
    queryFn: () => api.issueCards(issueIds),
    enabled: issueIds.length > 0,
    // A roll can change the eligible batch before the next cards GET completes.
    // Reuse only cards whose exact issue ids remain visible so existing cover
    // images stay mounted instead of briefly falling back to empty thumbnails.
    // The authoritative response replaces this placeholder once it arrives.
    placeholderData: (previous) => previous && ({
      items: previous.items.filter((card) => issueIds.includes(card.issue_id)),
    }),
  })
  // #6111: the die board's bounded projection is the first cover source in a
  // Roll session. Publish it so the rating view, post-rate notice and compact
  // triggers all reuse those URLs instead of issuing their own card requests.
  useEffect(() => {
    for (const card of cards.data?.items ?? []) {
      rememberIssueCover(queryClient, card.issue_id, card.cover_image_url)
    }
  }, [cards.data, queryClient])
  return cards
}

/**
 * Composed scoped snapshot (die + eligible ids + visible cards) for the
 * next Roll surface migration. Additive only: it is not wired into
 * RollPage yet, so the monolithic bootstrap remains authoritative and
 * no extra prod requests fire until a surface opts in.
 *
 * @param snoozedThreadIds - Temporary snoozed thread ids, argument, not a URL string.
 * @param api - Roll resources transport, injectable in tests.
 */
export function useRollResourceSnapshot(
  snoozedThreadIds: readonly number[] = [],
  api: RollResourcesApi = rollResourcesApi,
) {
  const dieState = useRollDieState(api)
  const eligible = useRollEligibleIssueIds(snoozedThreadIds, api)
  const issueIds = eligible.data?.issue_ids ?? []
  const cards = useRollIssueCards(issueIds, api)
  const isPending = dieState.isPending || eligible.isPending || (issueIds.length > 0 && cards.isPending)
  const isError = dieState.isError || eligible.isError || cards.isError
  return {
    dieState: dieState.data,
    eligibleIssueIds: eligible.data,
    issueCards: cards.data,
    isPending,
    isError,
    refetch: async () => {
      await Promise.all([
        dieState.refetch(),
        eligible.refetch(),
        // `refetch` ignores the query's `enabled` flag, and the Rust cards
        // route rejects an empty batch, so an empty pool must not refetch it.
        issueIds.length > 0 ? cards.refetch() : Promise.resolve(),
      ])
    },
  }
}
