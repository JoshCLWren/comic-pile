import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { queryKeys } from '../query/queryKeys'
import { releaseSubscriptionsApi } from '../services/api-release-subscriptions'

interface FollowReleasesActionProps {
  threadId: number
  /** Surface-owned button treatment. */
  className: string
}

/**
 * Follow a series' new releases from its thread (#7406). A follow belongs to
 * the thread; it needs only a confirmed ComicVine series, never a Reading List.
 * Threads without exactly one confirmed series render nothing.
 */
export default function FollowReleasesAction({ threadId, className }: FollowReleasesActionProps) {
  const queryClient = useQueryClient()
  const key = queryKeys.releaseSubscriptions.threadFollow(threadId)
  const followQuery = useQuery({
    queryKey: key,
    queryFn: () => releaseSubscriptionsApi.threadFollow(threadId),
  })
  const mutation = useMutation({
    mutationFn: (follow: boolean) =>
      follow
        ? releaseSubscriptionsApi.followThread(threadId)
        : releaseSubscriptionsApi.unfollowThread(threadId),
    onSettled: () => queryClient.invalidateQueries({ queryKey: queryKeys.releaseSubscriptions.all }),
  })

  const state = followQuery.data
  if (!state || (!state.following && !state.eligible)) {
    return null
  }
  const following = state.following && state.enabled
  const label = following ? 'Following releases' : 'Follow releases'

  return (
    <button
      type="button"
      onClick={() => mutation.mutate(!following)}
      disabled={mutation.isPending}
      aria-pressed={following}
      title={
        following
          ? 'New ComicVine issues are added to this series automatically. Click to stop.'
          : 'Add new ComicVine issues to this series automatically as they release.'
      }
      className={className}
    >
      {label}
    </button>
  )
}
