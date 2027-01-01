import { useEffect } from 'react'
import { keepPreviousData, useQuery, useQueryClient } from '@tanstack/react-query'
import { queryKeys } from '../query/queryKeys'
import { rememberIssueCover } from '../query/cacheEffects'
import { readRollSnoozes } from '../services/api-roll'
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
 * One canonical key and one fetch path serve every Roll consumer (#7492):
 * the snooze list is read from the browser cookie at request time, exactly as
 * `rollApi.offer` builds its payload, so a snooze change cannot mount a second
 * observer (and a second request) beside the one being invalidated.
 *
 * @param api - Roll resources transport, injectable in tests.
 */
export function useRollEligibleIssueIds(api: RollResourcesApi = rollResourcesApi) {
  const client = useQueryClient()
  return useQuery({
    queryKey: queryKeys.roll.eligibleIssueIdsAll(),
    queryFn: () => api.eligibleIssueIds(readRollSnoozes()),
    // The offer writes the result without reading the pool; the page reads it
    // once the result shows (#7511). A page that unmounts before that read
    // must not mount on the pre-write pool, so a committed write newer than
    // the last read forces one read on mount.
    refetchOnMount: (query) =>
      query.state.dataUpdatedAt < (client.getQueryData<number>(queryKeys.roll.committedWriteAt()) ?? 0)
        ? 'always'
        : true,
    // A snooze or unsnooze keeps this key and its last read while the scoped
    // refetch runs, so the Roll page never drops back to its full-page loader,
    // which looks like a page refresh (#6778). The committed-pool projection
    // still withholds that read until it was fetched after the committed write,
    // so no stale faces render.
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
 * Eligible Read Next continuation for the exact issue just rated (#8337).
 * The read starts only while the Just Rated popup is open for that issue,
 * so Roll's mount budget is unchanged and a destination is always resolved
 * against the newly saved rating and current eligibility. A null
 * destination (finished series, no eligible prerequisite, or a rating
 * undone since) omits the action.
 *
 * @param ratedIssueId - Exact rated issue, or null when no popup is open.
 * @param api - Roll resources transport, injectable in tests.
 */
export function useRollReadNext(
  ratedIssueId: number | null,
  api: RollResourcesApi = rollResourcesApi,
) {
  return useQuery({
    queryKey: queryKeys.roll.readNext(ratedIssueId ?? 0),
    queryFn: () => {
      if (ratedIssueId == null) throw new Error('Read Next needs a rated issue')
      return api.readNext(ratedIssueId)
    },
    enabled: ratedIssueId != null,
    // Eligibility is live state: reopening the popup for the same issue
    // after a hold, exclusion or undo elsewhere must re-resolve rather
    // than replay a destination that may no longer be eligible.
    staleTime: 0,
    refetchOnMount: 'always',
  })
}

/**
 * Composed scoped snapshot (die + eligible ids + visible cards). Additive
 * only: no production surface calls it yet, because RollPage reads the three
 * scoped resources directly and the retired bootstrap route is not a fallback.
 *
 * @param api - Roll resources transport, injectable in tests.
 */
export function useRollResourceSnapshot(api: RollResourcesApi = rollResourcesApi) {
  const dieState = useRollDieState(api)
  const eligible = useRollEligibleIssueIds(api)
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
