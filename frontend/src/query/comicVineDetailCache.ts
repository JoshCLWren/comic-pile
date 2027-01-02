/*
 * How long a ComicVine issue detail stays usable on the device (#8412).
 *
 * The detail read carries the issue, its series and its credits. Those facts
 * change only when a mapping changes or an import or refresh rewrites them, and
 * the cache effects for those writes invalidate the stored entries.
 */

import type { QueryClient, QueryKey } from '@tanstack/react-query'
import { comicVineKeys } from './comicVineKeys'
import { isObject } from '../utils/runtimeChecks'

export const COMICVINE_DETAIL_MAX_AGE_MS = 3 * 24 * 60 * 60 * 1000

/** Every issue's detail entry, without the other ComicVine reads. */
export const COMICVINE_DETAIL_PREFIX = comicVineKeys.issueIntelligence(0).slice(0, 2)

/**
 * Whether one cache entry is a finished detail that may be used for days.
 *
 * Only the plain per-issue read qualifies. The related-discovery variant has a
 * longer key and shows the reader's own read state. A missing mapping (null) or
 * incomplete metadata can be filled in by the server at any time.
 */
export function isLongLivedComicVineDetail(queryKey: QueryKey, data: unknown): boolean {
  return queryKey.length === COMICVINE_DETAIL_PREFIX.length + 1
    && COMICVINE_DETAIL_PREFIX.every((part, index) => queryKey[index] === part)
    && isObject(data)
    && 'metadata_status' in data
    && data.metadata_status === 'complete'
}

/**
 * Set the freshness and retention rules for issue details on one client. They
 * are query defaults so that entries restored from storage get them too.
 *
 * @param client - The client that holds the detail entries.
 * @param otherStaleTimeMs - Freshness for entries that are not finished details.
 */
export function applyComicVineDetailDefaults(client: QueryClient, otherStaleTimeMs: number): void {
  client.setQueryDefaults(COMICVINE_DETAIL_PREFIX, {
    staleTime: (query) => isLongLivedComicVineDetail(query.queryKey, query.state.data)
      ? COMICVINE_DETAIL_MAX_AGE_MS
      : otherStaleTimeMs,
    gcTime: COMICVINE_DETAIL_MAX_AGE_MS,
  })
}
