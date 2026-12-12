import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import {
  releaseSubscriptionsApi,
  type ReleaseSourceCreateRequest,
} from '../services/api-release-subscriptions'
import { queryKeys } from '../query/queryKeys'
import { invalidateReleaseSubscriptions } from '../query/cacheEffects'

/** Followed ComicVine volumes for one owned Reading List. */
export function useReleaseSources(listId: number | null) {
  return useQuery({
    queryKey: listId ? queryKeys.releaseSubscriptions.sources(listId) : [],
    queryFn: () => releaseSubscriptionsApi.list(listId!),
    enabled: listId != null,
  })
}

/** Confirmed volume mappings that the Reading List can still follow. */
export function useReleaseCandidates(listId: number | null) {
  return useQuery({
    queryKey: listId ? queryKeys.releaseSubscriptions.candidates(listId) : [],
    queryFn: () => releaseSubscriptionsApi.candidates(listId!),
    enabled: listId != null,
  })
}

/** Persisted release-source sync state for the signed-in reader. */
export function useReleaseSyncStatus() {
  return useQuery({
    queryKey: queryKeys.releaseSubscriptions.syncStatus(),
    queryFn: () => releaseSubscriptionsApi.syncStatus(),
  })
}

/** Follow one confirmed ComicVine volume for a Thread in the Reading List. */
export function useFollowReleaseSource(listId: number) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (payload: ReleaseSourceCreateRequest) =>
      releaseSubscriptionsApi.follow(payload),
    onSuccess: () => invalidateReleaseSubscriptions(client, listId),
  })
}

/** Enable or disable one followed volume without deleting its subscription. */
export function useSetReleaseSourceEnabled(listId: number) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: ({ sourceId, enabled }: { sourceId: number; enabled: boolean }) =>
      releaseSubscriptionsApi.setEnabled(sourceId, enabled),
    onSuccess: () => invalidateReleaseSubscriptions(client, listId),
  })
}

/** Stop following one volume. Comics and Reading List entries are untouched. */
export function useRemoveReleaseSource(listId: number) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (sourceId: number) => releaseSubscriptionsApi.remove(sourceId),
    onSuccess: () => invalidateReleaseSubscriptions(client, listId),
  })
}
