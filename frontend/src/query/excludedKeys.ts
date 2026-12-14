/* excluded query keys (#6897): kept beside queryKeys.ts so excluded changes edit only this file. */

import { normalizedSearch } from './keyNormalization'
import type { QueueSort } from './queueKeys'

export interface ExcludedPageKeyOptions {
  search?: string
  sort: QueueSort
  pageToken?: string | null
  pageSize: number
}

/**
 * Series the reader removed from the active queue without deleting (#3807).
 * The rows are untouched, so this list is the discoverable library view they
 * are restored from; it therefore has to be refreshed whenever queue
 * membership changes, and it never participates in the active Queue loader.
 */
export const excludedKeys = {
  all: ['excluded'] as const,
  pages: () => ['excluded', 'pages'] as const,
  list: ({ search, sort, pageSize }: { search?: string; sort: QueueSort; pageSize: number }) =>
    ['excluded', 'pages', { search: normalizedSearch(search), sort, pageSize }] as const,
  page: ({ search, sort, pageToken, pageSize }: ExcludedPageKeyOptions) =>
    [
      'excluded',
      'pages',
      {
        search: normalizedSearch(search),
        sort,
        pageToken: pageToken ?? null,
        pageSize,
      },
    ] as const,
  /** Prefix for every scoped excluded-member-status read. */
  memberStatusAll: () => ['excluded', 'member-status'] as const,
  /**
   * Canonical key for resolving which specific thread IDs are currently
   * excluded, scoped to the requested member set. Used by container-level
   * bulk restore to determine restorable members without relying on a single
   * excluded-page snapshot.
   */
  memberStatus: (threadIds: number[]) =>
    ['excluded', 'member-status', [...new Set(threadIds)].sort((a, b) => a - b)] as const,
}
