import { useQuery } from '@tanstack/react-query'
import {
  creatorShowcaseApi as defaultApi,
  type CreatorShowcaseApi,
} from '../services/api-creator-showcase'
import { queryKeys } from '../query/queryKeys'

/**
 * Read one bounded set of ambient cover scenes for the signed-in reader (#6267).
 *
 * This is a decorative read: it never blocks page data, never polls, and is
 * skipped entirely when the calling surface is hidden (for example the Roll
 * side gallery below `xl`). Scenes stay stable in the shared cache across
 * surfaces; canonical credit and cover invalidations refresh them in place.
 */
export function useCreatorShowcase(enabled = true, api?: CreatorShowcaseApi) {
  const showcaseApi = api ?? defaultApi
  const query = useQuery({
    queryKey: queryKeys.creators.ambientShowcase(),
    queryFn: ({ signal }) => showcaseApi.get(signal),
    enabled,
    staleTime: 5 * 60_000,
    gcTime: 10 * 60_000,
    retry: 1,
  })

  return {
    data: query.data,
    isError: query.isError,
  }
}
