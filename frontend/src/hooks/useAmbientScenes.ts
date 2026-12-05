import { useQuery } from '@tanstack/react-query'
import { queryKeys } from '../query/queryKeys'
import { fetchAmbientScenes } from '../services/api-ambient-scenes'

export function useAmbientScenes(enabled = true) {
  return useQuery({
    queryKey: queryKeys.creators.ambientScenes(),
    queryFn: fetchAmbientScenes,
    enabled,
    staleTime: 5 * 60 * 1000,
    gcTime: 30 * 60 * 1000,
    refetchOnWindowFocus: false,
  })
}
