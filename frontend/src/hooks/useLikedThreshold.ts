import { useContext } from 'react'
import { QueryClientContext, useQuery } from '@tanstack/react-query'
import { AuthContext } from '../contexts/AuthContext'
import { preferencesKeys } from '../query/preferencesKeys'
import { queryClient } from '../query/queryClient'
import { preferencesApi } from '../services/api-preferences'

import { defaultLikedThreshold } from '../utils/likedThreshold'

export function useLikedPreference() {
  const auth = useContext(AuthContext)
  const reader = auth?.authState?.user
  const client = useContext(QueryClientContext) ?? queryClient
  const key = [...preferencesKeys.detail(), reader?.id ?? reader?.username ?? null] as const
  const query = useQuery({
    queryKey: key,
    queryFn: preferencesApi.get,
    enabled: auth?.authState?.status === 'authenticated' && reader != null,
    staleTime: 5 * 60 * 1000,
  }, client)
  return { query, client, key }
}

export function useLikedThreshold(): number {
  return useLikedPreference().query.data?.liked_threshold ?? defaultLikedThreshold
}
