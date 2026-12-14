/* completed query keys (#6897): kept beside queryKeys.ts so completed changes edit only this file. */

import { normalizedSearch } from './keyNormalization'
import type { QueueSort } from './queueKeys'

export interface CompletedPageKeyOptions {
  search?: string
  sort: QueueSort
  pageToken?: string | null
  pageSize: number
}

export const completedKeys = {
  all: ['completed'] as const,
  pages: () => ['completed', 'pages'] as const,
  /**
   * Canonical bounded/infinite Completed list key. `pageToken` is intentionally
   * excluded so the key stays stable across cursor pages; the cursor lives in
   * `pageParam`, not the key. Changing `search`, `sort`, or `pageSize` becomes
   * a distinct query that resets to the first compatible page.
   */
  list: ({ search, sort, pageSize }: { search?: string; sort: QueueSort; pageSize: number }) =>
    ['completed', 'pages', { search: normalizedSearch(search), sort, pageSize }] as const,
  page: ({ search, sort, pageToken, pageSize }: CompletedPageKeyOptions) =>
    [
      'completed',
      'pages',
      {
        search: normalizedSearch(search),
        sort,
        pageToken: pageToken ?? null,
        pageSize,
      },
    ] as const,
}
