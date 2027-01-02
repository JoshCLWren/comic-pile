import { useQuery } from '@tanstack/react-query'
import { creatorTeamChemistryApi } from '../services/creatorTeamChemistryApi'
import { creatorAreaFocusRefetch, creatorAreaGcTime, creatorAreaStaleTime } from '../query/creatorVersionFreshness'
import { queryKeys } from '../query/queryKeys'
import type { CreatorTeamChemistryResponse } from '../types/index'

export function useCreatorTeamChemistry(enabled = true) {
  const { data, isPending, isError, error, refetch } = useQuery<CreatorTeamChemistryResponse>({
    queryKey: queryKeys.creators.teamChemistry(),
    queryFn: () => creatorTeamChemistryApi.getChemistry(),
    enabled,
    staleTime: creatorAreaStaleTime(10 * 60 * 1000), // 10 minutes, or the library version's grace
    gcTime: creatorAreaGcTime(),
    refetchOnWindowFocus: creatorAreaFocusRefetch(),
  })

  return { data, isPending, isError, error, refetch }
}
