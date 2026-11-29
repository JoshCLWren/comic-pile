import { defaultHttpClient, type HttpClient } from './httpClient'
import {
  createNativeV2Client,
  type ReaderStatsRequest,
  type ReaderStatsResponse,
} from '../generated/nativeV2Client'

/** Owner-scoped reading statistics returned by `GET /api/v2/reader-stats`. */
export type ReaderStats = ReaderStatsResponse

/**
 * The browser's IANA zone, used for every reader-local day boundary.
 *
 * A missing or unavailable zone falls back to UTC rather than guessing a
 * session zone; the API validates the name before it reaches PostgreSQL.
 */
export function readerLocalTimeZone(): string {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC'
  } catch {
    return 'UTC'
  }
}

/**
 * Build the reader-stats service bound to an HTTP client.
 *
 * The generated v2 client owns the URL, method and query contract; this adapter
 * only supplies the bounded range and the reader's current IANA zone.
 */
export function createReaderStatsApi(client: HttpClient) {
  const nativeV2 = createNativeV2Client(client)

  return {
    /**
     * Read the aggregate for the last `days` local dates, inclusive of today.
     */
    get: async (days: number): Promise<ReaderStats> => {
      const query: NonNullable<ReaderStatsRequest['query']> = {
        days,
        timezone: readerLocalTimeZone(),
      }
      return nativeV2.readerStats({ query })
    },
  }
}

/** Reader-stats service surface the page depends on. */
export type ReaderStatsApi = ReturnType<typeof createReaderStatsApi>

export const readerStatsApi = createReaderStatsApi(defaultHttpClient())
