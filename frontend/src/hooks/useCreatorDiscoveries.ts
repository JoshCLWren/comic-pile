import { useQuery } from '@tanstack/react-query'
import { creatorDiscoveryApi } from '../services/creatorDiscoveryApi'
import { creatorAreaFocusRefetch, creatorAreaStaleTime } from '../query/creatorVersionFreshness'
import { queryKeys } from '../query/queryKeys'
import type { CreatorDiscoveryResponse } from '../types/index'

/**
 * Load the authenticated user's bounded, explainable taste-discovery views.
 *
 * Discovery is an optional exploration mode, so the query only runs when its
 * surface is visible; `enabled` defaults to true for callers that always render
 * it.
 */
export function useCreatorDiscoveries(enabled = true) {
  const { data, isPending, isError, error, refetch } = useQuery<CreatorDiscoveryResponse>({
    queryKey: queryKeys.creators.discoveries(),
    queryFn: () => creatorDiscoveryApi.getDiscoveries(),
    enabled,
    staleTime: creatorAreaStaleTime(0),
    refetchOnWindowFocus: creatorAreaFocusRefetch(),
  })

  return { data, isPending, isError, error, refetch }
}
