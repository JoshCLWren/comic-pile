import { useQuery } from '@tanstack/react-query'
import type { QueryClient } from '@tanstack/react-query'
import { useMemo } from 'react'
import { queryKeys } from '../../query/queryKeys'
import { readRollSnoozes } from '../../services/api-roll'
import { resolveSnoozedSeriesCovers } from './resolveSnoozedSeriesCovers'

export interface UseSnoozedSeriesResult {
  /** One entry per snoozed series, with title for the chip label. */
  snoozedThreads: Array<{ id: number; title: string }>
  /** Cover URL per snoozed series id, undefined while the query has not loaded. */
  snoozedCovers: Record<number, string | null> | undefined
  /** Count of snoozed series: holds from the cookie before covers load. */
  snoozedCount: number
}

/**
 * Owns the Roll snoozed-series chips data: the browser snooze cookie ids, the
 * bounded threads lookup for titles and covers, and the derived chip arrays
 * and count. A pure extraction of the inline query and memos formerly in
 * `RollPage`.
 */
export function useSnoozedSeries({
  queryClient,
  isRatingView,
}: {
  queryClient: QueryClient
  isRatingView: boolean
}): UseSnoozedSeriesResult {
  const snoozedThreadIds = readRollSnoozes()
  const snoozedCoverQuery = useQuery({
    queryKey: queryKeys.roll.snoozedSeriesCovers(snoozedThreadIds),
    queryFn: () => resolveSnoozedSeriesCovers(snoozedThreadIds, queryClient),
    // No covers are needed while the rating view is open; the shelf is hidden.
    enabled: snoozedThreadIds.length > 0 && !isRatingView,
    // Reopening after mapping corrections must never retain a stale cover.
    staleTime: 0,
  })
  // Transform snoozed series info to the format expected by ThreadPool.
  // snoozedThreads provides title for each chip; snoozedCovers provides the thumbnail.
  const snoozedThreads: Array<{ id: number; title: string }> = useMemo(() => {
    const data = snoozedCoverQuery.data
    if (!data) return []
    return Object.entries(data).map(([id, info]) => ({
      id: Number(id),
      title: info.title,
    }))
  }, [snoozedCoverQuery.data])
  const snoozedCovers = useMemo<Record<number, string | null> | undefined>(() => {
    const data = snoozedCoverQuery.data
    if (!data) return undefined
    return Object.fromEntries(
      Object.entries(data).map(([id, info]) => [Number(id), info.coverUrl]),
    )
  }, [snoozedCoverQuery.data])
  const snoozedCount = Math.max(snoozedThreads.length, snoozedThreadIds.length)
  return { snoozedThreads, snoozedCovers, snoozedCount }
}
