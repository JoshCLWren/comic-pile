/* readerStats query keys (#6897): kept beside queryKeys.ts so readerStats changes edit only this file. */

/**
 * Reader-owned aggregates derived from the same activity stream as History
 * (#5694). Invalidated with activity after every read/unread/undo write.
 */
export const readerStatsKeys = {
  all: ['readerStats'] as const,
  range: ({ days, timezone }: { days: number; timezone: string }) =>
    ['readerStats', 'range', { days, timezone }] as const,
}
