import { normalizedSearch } from './keyNormalization'
import type { QueueBrowseFilter } from '../types/threadQueue'

export type QueueSort = 'position' | 'alphabetical' | 'created'

export type QueueBrowseKey = QueueBrowseFilter

export interface QueuePageKeyOptions {
  search?: string
  sort: QueueSort
  browse?: QueueBrowseKey
  /** Selected tag ids (#8277); canonicalized before they enter the key. */
  tags?: readonly number[]
  pageToken?: string | null
  pageSize: number
}

/** One canonical tag set per selection, whatever order chips were tapped. */
function canonicalTags(tags: readonly number[] | undefined): number[] {
  return [...new Set((tags ?? []).filter((id) => Number.isInteger(id) && id > 0))].sort(
    (a, b) => a - b,
  )
}

/**
 * Canonical Queue query keys (#3261, #6204).
 *
 * `pageToken` is intentionally excluded from list keys so a key stays stable
 * across cursor pages; the cursor lives in `pageParam`. Changing `search`,
 * `sort`, `browse` or `pageSize` becomes a distinct query that resets to the
 * first compatible page.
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
    tags?: readonly number[]
    pageSize: number
  }) =>
    [
      'queue',
      'pages',
      { search: normalizedSearch(search), sort, browse, tags: canonicalTags(tags), pageSize },
    ] as const,
  page: ({ search, sort, browse = 'all', tags, pageToken, pageSize }: QueuePageKeyOptions) =>
    [
      'queue',
      'pages',
      {
        search: normalizedSearch(search),
        sort,
        browse,
        tags: canonicalTags(tags),
        pageToken: pageToken ?? null,
        pageSize,
      },
    ] as const,
}
