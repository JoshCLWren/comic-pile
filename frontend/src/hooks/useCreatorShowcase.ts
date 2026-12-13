import { useQuery } from '@tanstack/react-query'
import {
  creatorsApi as defaultCreatorsApi,
  type CreatorShowcaseResponse,
} from '../services/api-creators'
import { queryKeys } from '../query/queryKeys'

export interface CreatorShowcaseApi {
  getShowcase: () => Promise<CreatorShowcaseResponse>
}

/**
 * Read the bounded creator showcase projection once per session visit.
 *
 * The query is auth-scoped via the session cache (cleared on account switch)
 * and uses an infinite stale time with no refetch/polling so a page visit
 * issues at most one showcase request.
 */
export function useCreatorShowcase(
  api?: CreatorShowcaseApi,
  options: { enabled?: boolean } = {},
) {
  const creatorsApi = api ?? defaultCreatorsApi
  return useQuery<CreatorShowcaseResponse>({
    queryKey: queryKeys.creators.showcase(),
    queryFn: () => creatorsApi.getShowcase(),
    enabled: options.enabled ?? true,
    staleTime: Infinity,
    gcTime: Infinity,
    refetchOnMount: false,
    refetchOnWindowFocus: false,
    refetchOnReconnect: false,
    retry: false,
  })
}
