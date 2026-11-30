import { skipToken, useQuery } from '@tanstack/react-query'
import { queryKeys } from '../query/queryKeys'

/**
 * Read a cover URL that another surface already loaded (#6111).
 *
 * This is a cache-only entry: nothing is fetched here. Card queries seed it
 * through `rememberIssueCover`, and surfaces that only need artwork can render
 * from it without opening a second issue-card request for the same issue.
 *
 * @param issueId - Canonical owned issue id, or null when no cover applies.
 * @returns The exact provider URL already held in the session cache.
 */
export function useIssueCover(issueId: number | null | undefined): string | null {
  const { data } = useQuery<string | null>({
    queryKey: queryKeys.covers.issue(issueId ?? -1),
    queryFn: skipToken,
  })
  return data ?? null
}
