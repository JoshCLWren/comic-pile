import { skipToken, useQuery } from '@tanstack/react-query'
import { queryKeys } from '../query/queryKeys'
import type { RollResultView } from '../types'

/**
 * Read the result view a successful offer seeded for one issue (#7511).
 *
 * This is a cache-only entry: nothing is fetched here. The offer writes it
 * through `applyRollOfferResponse`, so the result screen shows the cover,
 * credits, tags and reason before any other read lands.
 */
export function useRollResultView(issueId: number | null | undefined): RollResultView | null {
  const { data } = useQuery<RollResultView>({
    queryKey: queryKeys.roll.resultView(issueId ?? -1),
    queryFn: skipToken,
  })
  return data ?? null
}
