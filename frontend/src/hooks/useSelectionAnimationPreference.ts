import { useContext } from 'react'
import { QueryClientContext, useMutation, useQuery } from '@tanstack/react-query'
import { AuthContext } from '../contexts/AuthContext'
import { preferencesKeys } from '../query/preferencesKeys'
import { queryClient } from '../query/queryClient'
import { preferencesApi } from '../services/api-preferences'
import type { SelectionAnimationPreference, SelectionAnimationUnlockContext } from '../pages/RollPage/selectionAnimations'

const DEFAULT_PREFERENCE: SelectionAnimationPreference = 'auto'

interface SelectionAnimationOptions {
  /** When false, skip the read (Roll page mounts before auth settles). */
  enabled?: boolean
}

export function useSelectionAnimationPreference({ enabled = true }: SelectionAnimationOptions = {}) {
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
  const save = useMutation({
    mutationFn: ({ value }: { value: SelectionAnimationPreference; key: typeof key }) =>
      preferencesApi.patch({ selection_animation_preference: value }),
    onSuccess: (updated, request) => client.setQueryData(request.key, updated),
  }, client)

  const raw = query.data?.selection_animation_preference
  // SAFETY: the backend validates selection_animation_preference to the allowed enum values.
  const preference = (raw as SelectionAnimationPreference | undefined) ?? DEFAULT_PREFERENCE
  const unlockRaw = query.data?.selection_animation_unlock
  const unlock: SelectionAnimationUnlockContext | null = unlockRaw
    ? {
        completedReads: unlockRaw.completed_reads,
        distinctSeriesRead: unlockRaw.distinct_series_read,
        completedRollCount: unlockRaw.completed_roll_count,
      }
    : null
  const unlockedIds = unlockRaw?.unlocked ?? ['die', 'wheel']

  return { query, save, key, canRead, preference, unlock, unlockedIds, client }
}
