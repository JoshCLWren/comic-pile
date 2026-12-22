import { useContext } from 'react'
import { QueryClientContext, useQuery } from '@tanstack/react-query'
import { AuthContext } from '../contexts/AuthContext'
import { preferencesKeys } from '../query/preferencesKeys'
import { queryClient } from '../query/queryClient'
import { preferencesApi } from '../services/api-preferences'

import { defaultLikedThreshold } from '../utils/likedThreshold'

export interface LikedPreferenceOptions {
  /**
   * Whether to start the preferences read. Surfaces that mount before the
   * reader opens a rating (the Roll page) pass false, so the shared Roll mount
   * budget does not gain a read it never uses (#4276).
   */
  enabled?: boolean
}

export function useLikedPreference({ enabled = true }: LikedPreferenceOptions = {}) {
  const auth = useContext(AuthContext)
  const reader = auth?.authState?.user
  const client = useContext(QueryClientContext) ?? queryClient
  const key = [...preferencesKeys.detail(), reader?.id ?? reader?.username ?? null] as const
  const canRead = enabled && auth?.authState?.status === 'authenticated' && reader != null
  const query = useQuery({
    queryKey: key,
    queryFn: preferencesApi.get,
    enabled: canRead,
    staleTime: 5 * 60 * 1000,
  }, client)
  return { query, client, key, canRead }
}

export function useLikedThreshold(options: LikedPreferenceOptions = {}): number {
  return useLikedPreference(options).query.data?.liked_threshold ?? defaultLikedThreshold
}
