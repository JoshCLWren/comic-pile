import type { components } from '../generated/openapi'
import { defaultHttpClient, type HttpClient } from './httpClient'
import { typedOperation } from './typedOperation'

/** Owner-scoped reading statistics returned by `GET /api/v2/readerStats`. */
export type ReaderStats = components['schemas']['ReaderStatsResponse']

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
 * The operation contract owns the URL, method and query types; this adapter
 * only supplies the bounded range and the reader's current IANA zone.
 */
export function createReaderStatsApi(client: HttpClient) {
  return {
    /**
     * Read the aggregate for the last `days` local dates, inclusive of today.
     */
    get: (days: number): Promise<ReaderStats> =>
      typedOperation(client, 'get', '/api/v2/readerStats', {
        query: { days, timezone: readerLocalTimeZone() },
      }),
  }
}

/** Reader-stats service surface the page depends on. */
export type ReaderStatsApi = ReturnType<typeof createReaderStatsApi>

export const readerStatsApi = createReaderStatsApi(defaultHttpClient())
