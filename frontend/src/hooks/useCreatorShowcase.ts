import { useQuery } from '@tanstack/react-query'
import { creatorsApi } from '../services/api-creators'
import { queryKeys } from '../query/queryKeys'
import type { CreatorShowcaseResponse } from '../services/api-creators'

/**
 * Load the authenticated user's bounded creator showcase projection.
 *
 * The showcase returns up to four ranked creator scenes (up to six rated issues
 * each, at most 24 distinct issues total) plus an unranked mixed-collection
 * fallback scene. The query only runs when its surface is visible; `enabled`
 * defaults to true for callers that always render it.
 */
export function useCreatorShowcase(enabled = true) {
  const { data, isPending, isError, error, refetch } = useQuery<CreatorShowcaseResponse>({
    queryKey: queryKeys.creators.showcase(),
    queryFn: () => creatorsApi.getShowcase(),
    enabled,
  })

  return { data, isPending, isError, error, refetch }
}