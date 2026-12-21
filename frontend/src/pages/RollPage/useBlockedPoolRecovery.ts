import { useMemo } from 'react'
import { useQuery } from '@tanstack/react-query'
import { useReadingBoundaries } from '../../hooks/useReadingBoundaries'
import { queryKeys } from '../../query/queryKeys'
import { threadsApi } from '../../services/api-threads'
import type { ReadingBoundaryExplanation } from '../../services/api-reading-boundaries'

/** The first Queue page is the whole bounded input; the server caps the boundary batch. */
const BLOCKED_POOL_PAGE_SIZE = 50

export interface BlockedPoolRecoveryState {
  /** The first blocked series, in Queue order, that names a waiting comic. */
  explanation: ReadingBoundaryExplanation | null
  isPending: boolean
  isError: boolean
  retry: () => void
}

/**
 * Names the first readable comic behind an all-blocked Roll pool (#6156).
 *
 * Reads one bounded Queue page and one reading-boundary batch for it, only
 * while the pool is empty because every in-play series is blocked. The
 * reading-boundary evaluator stays the only blocking authority; this hook
 * selects among its answers and never evaluates, reorders or writes.
 */
export function useBlockedPoolRecovery(enabled: boolean): BlockedPoolRecoveryState {
  const threads = useQuery({
    queryKey: queryKeys.roll.blockedPoolThreads(),
    queryFn: ({ signal }) =>
      threadsApi.list({ sort: 'position', page_size: BLOCKED_POOL_PAGE_SIZE }, null, { signal }),
    enabled,
  })
  const threadIds = useMemo(
    () => (threads.data?.threads ?? [])
      .filter((thread) => thread.status !== 'completed')
      .map((thread) => thread.id),
    [threads.data],
  )
  const boundaries = useReadingBoundaries(threadIds, enabled)
  const explanation = useMemo(() => {
    for (const id of threadIds) {
      const candidate = boundaries.data?.threads[id]
      if (
        candidate?.state === 'blocked' &&
        candidate.blockers.some((blocker) => blocker.waiting_on.length > 0)
      ) {
        return candidate
      }
    }
    return null
  }, [boundaries.data, threadIds])
  return {
    explanation,
    isPending: enabled && (threads.isPending || (threadIds.length > 0 && boundaries.isPending)),
    isError: threads.isError || boundaries.isError,
    retry: () => {
      void threads.refetch()
      void boundaries.refetch()
    },
  }
}
