import { normalizedSearch, normalizedTags } from './keyNormalization'
import type { QueueBrowseFilter } from '../types/threadQueue'

export type QueueSort = 'position' | 'alphabetical' | 'created'

export type QueueBrowseKey = QueueBrowseFilter

export interface QueuePageKeyOptions {
  search?: string
  sort: QueueSort
  browse?: QueueBrowseKey
  /** Selected effective-tag ids for the Queue tag filter (#8277). */
  tags?: readonly number[] | null
  pageToken?: string | null
  pageSize: number
}

/**
 * Canonical Queue query keys (#3261, #6204, #8277).
 *
 * `pageToken` is intentionally excluded from list keys so a key stays stable
 * across cursor pages; the cursor lives in `pageParam`. Changing `search`,
 * `sort`, `browse`, the `tags` selection or `pageSize` becomes a distinct
 * query that resets to the first compatible page.
 */
export const queueKeys = {
  all: ['queue'] as const,
  pages: () => ['queue', 'pages'] as const,
  /** Authoritative `active_count` alone (#3261), beside `pages` so it never joins a page reset. */
  activeCount: () => ['queue', 'active-count'] as const,
  list: ({
    search,
    sort,
    browse = 'all',
    tags,
    pageSize,
  }: {
    search?: string
    sort: QueueSort
    browse?: QueueBrowseKey
    tags?: readonly number[] | null
    pageSize: number
  }) =>
    [
      'queue',
      'pages',
      { search: normalizedSearch(search), sort, browse, tags: normalizedTags(tags), pageSize },
    ] as const,
  page: ({ search, sort, browse = 'all', tags, pageToken, pageSize }: QueuePageKeyOptions) =>
    [
      'queue',
      'pages',
      {
        search: normalizedSearch(search),
        sort,
        browse,
        tags: normalizedTags(tags),
        pageToken: pageToken ?? null,
        pageSize,
      },
    ] as const,
}
