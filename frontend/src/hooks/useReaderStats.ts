import { useQuery } from '@tanstack/react-query'
import {
  readerLocalTimeZone,
  readerStatsApi as defaultReaderStatsApi,
  type ReaderStatsApi,
} from '../services/api-reader-stats'
import { queryKeys } from '../query/queryKeys'

/**
 * Read the authenticated reader's bounded statistics aggregate.
 *
 * The server owns all aggregation and owner isolation; this hook only selects
 * a stable range key. Invalidations from Mark Read, Mark Unread and Undo flow
 * through `queryKeys.readerStats.all`, so the page reconciles without a reload.
 */
export function useReaderStats(days: number, api?: ReaderStatsApi) {
  const readerStatsApi = api ?? defaultReaderStatsApi
  const query = useQuery({
    queryKey: queryKeys.readerStats.range({ days, timezone: readerLocalTimeZone() }),
    queryFn: () => readerStatsApi.get(days),
  })

  return {
    data: query.data,
    isPending: query.isPending,
    isError: query.isError,
    error: query.error instanceof Error ? query.error : new Error('Failed to load reading stats'),
    refetch: query.refetch,
    isFetching: query.isFetching,
  }
}
