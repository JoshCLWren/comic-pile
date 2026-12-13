/* activity query keys (#6897): kept beside queryKeys.ts so activity changes edit only this file. */

import { normalizeActivityFilters, type ActivityFilters } from '../utils/activityFilters'

/**
 * Owner-scoped activity history (`GET /api/v2/activity`).
 *
 * The cursor lives in `pageParam`, not the key, so every activity page shares
 * one stable key and a refresh reloads the stream from its first page.
 * Normalized filters are part of the key: changing a filter starts a fresh
 * server-side stream instead of re-sorting cached pages in the browser.
 */
export const activityKeys = {
  all: ['activity'] as const,
  pages: () => ['activity', 'pages'] as const,
  list: ({ pageSize, filters }: { pageSize: number; filters?: ActivityFilters }) =>
    ['activity', 'pages', { pageSize, filters: normalizeActivityFilters(filters) }] as const,
}
