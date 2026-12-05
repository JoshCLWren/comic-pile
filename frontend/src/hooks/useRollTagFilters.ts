import { useMutation, useQuery } from '@tanstack/react-query'
import { rollApi } from '../services/api-roll'
import type { UpdateRollTagFiltersPayload } from '../types/rollBootstrap'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import { invalidateAfterRollTagFilterUpdate } from '../query/tagCacheEffects'

/**
 * The reader's persistent Roll include/exclude tag constraint (#5962).
 *
 * An absent server setting is the neutral state, so the Roll board renders
 * normally while this read settles or fails.
 */
export function useRollTagFilters() {
  return useQuery({
    queryKey: queryKeys.roll.tagFilters(),
    queryFn: () => rollApi.tagFilters(),
  })
}

/**
 * Replace the reader's persistent Roll tag constraint.
 *
 * A successful write invalidates the constraint itself plus the canonical pool
 * reads it narrows. No die, snooze or Queue state is touched.
 */
export function useUpdateRollTagFilters() {
  return useMutation({
    mutationFn: (payload: UpdateRollTagFiltersPayload) =>
      rollApi.updateTagFilters(payload),
    onSuccess: async () => {
      await invalidateAfterRollTagFilterUpdate(queryClient)
    },
  })
}
