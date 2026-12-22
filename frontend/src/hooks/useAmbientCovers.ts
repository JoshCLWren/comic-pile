import { useCallback, useEffect, useMemo, useState, useSyncExternalStore } from 'react'
import { useQueryClient, type InfiniteData } from '@tanstack/react-query'
import { createNativeV2Client, type CoverPoolResponse } from '../generated/nativeV2Client'
import { defaultHttpClient } from '../services/httpClient'
import { useInfiniteCollection } from '../pagination/useInfiniteCollection'
import { queryKeys } from '../query/queryKeys'
import { coverUrlForDisplay } from '../utils/coverImageSource'
import { AMBIENT_CANVAS_MAX_TILES, type AmbientCoverReference } from '../components/AmbientCoverCanvas'

import { useAmbientRotation } from './useAmbientRotation'
import { useSameItems } from './useSameItems'

const client = createNativeV2Client(defaultHttpClient())
// Eight normal pages would fill three maximum-size walls. Allow extra pages
// for individual failed loads, but stop even on a stream of bad cursors/art.
const MAX_PAGES = 16
const PAGE_SIZE = 24

const NO_SPOTLIGHT: AmbientCoverReference[] = []

export interface AmbientControls {
  /** Current authenticated reader, never sent as a request parameter. */
  ownerId: number
  enabled?: boolean
  suspended?: boolean
  paused?: boolean
  /**
   * References preferred among the tile refs (the current spotlight scene).
   * They only take priority: the ambient pool still supplies every remaining
   * tile, a cover already in the pool is never repeated, and the pool alone
   * fills the wall when there is no spotlight.
   */
  spotlight?: AmbientCoverReference[]
}

/**
 * Prioritize spotlight references ahead of the reader pool, collapsing
 * duplicates on the exact compact URL so no tile repeats artwork.
 */
function mergeSpotlight(
  spotlight: AmbientCoverReference[],
  pool: AmbientCoverReference[],
  failed: Set<string> = new Set(),
): AmbientCoverReference[] {
  if (spotlight.length === 0) return pool
  const seen = new Set<string>()
  const merged: AmbientCoverReference[] = []
  for (const reference of [...spotlight, ...pool]) {
    const src = coverUrlForDisplay(reference.coverUrl, 'compact')
    if (!src || seen.has(src) || failed.has(src)) continue
    seen.add(src)
    merged.push({ id: reference.id, coverUrl: src })
  }
  return merged
}

function subscribe(listener: () => void) {
  document.addEventListener('visibilitychange', listener)
  return () => document.removeEventListener('visibilitychange', listener)
}

function hidden() {
  return document.visibilityState === 'hidden'
}

function usable(pages: CoverPoolResponse[], failed: Set<string>) {
  const seen = new Set<string>()
  const covers: AmbientCoverReference[] = []
  for (const page of pages) {
    const items = Array.isArray(page?.items) ? page.items : []
    for (const item of items) {
      const src = coverUrlForDisplay(item?.image_url?.trim(), 'compact')
      if (!src || seen.has(src) || failed.has(src)) continue
      seen.add(src)
      covers.push({ id: item.issue_id, coverUrl: src })
    }
  }
  return covers
}

/** Grow one reader's wall only on demand. Rotation requests only the next batch. */
export function useAmbientCovers(
  tileCount: number,
  { ownerId, enabled = true, suspended = false, paused = false, spotlight }: AmbientControls,
) {
  const isHidden = useSyncExternalStore(subscribe, hidden, () => true)
  const target = Math.min(tileCount, AMBIENT_CANVAS_MAX_TILES)
  const active = enabled && ownerId > 0 && !suspended && !paused && !isHidden && target > 0
  const stableSpotlight = useSameItems(spotlight ?? NO_SPOTLIGHT)
  const cache = useQueryClient()
  const queryKey = queryKeys.covers.ambient(ownerId)
  const [failed, setFailed] = useState(() => new Set<string>())
  const onCoverError = useCallback((src: string) => {
    setFailed(previous => previous.has(src) ? previous : new Set(previous).add(src))
  }, [])
  const { data, hasNextPage, isFetching, isError, fetchNextPage } = useInfiniteCollection<
    CoverPoolResponse['items'][number], CoverPoolResponse
  >({
    queryKey,
    enabled: active,
    initialPageParam: null,
    queryFn: async ({ pageParam }) => {
      const pages = cache.getQueryData<InfiniteData<CoverPoolResponse>>(queryKey)?.pages
      const count = pageParam && pages ? usable(pages, failed).length : 0
      const page = await client.coverPool({
        query: {
          limit: Math.min(PAGE_SIZE, Math.max(1, Math.max(target, need) - count)),
          page_token: pageParam ?? undefined,
        },
      })
      // A decorative wall must never take the page down (#7799): a malformed
      // or unexpected body is treated as no covers, not a render crash.
      return Array.isArray(page?.items) ? page : { items: [], next_page_token: null }
    },
    selectPage: page => (Array.isArray(page?.items) ? page.items : []),
    getNextPageParam: (page, pages) =>
      pages.length < MAX_PAGES && typeof page?.next_page_token === 'string' && page.next_page_token
        ? page.next_page_token
        : null,
    staleTime: Infinity,
    retry: false,
    refetchOnWindowFocus: false,
  })
  const pool = useMemo(
    () => mergeSpotlight(stableSpotlight, usable(data?.pages ?? [], failed), failed),
    [data, failed, stableSpotlight],
  )
  const { covers, need, rotating } = useAmbientRotation(pool, target, active, !!hasNextPage && !isError)
  useEffect(() => {
    if (active && !hidden() && !isError && !isFetching && hasNextPage && pool.length < Math.max(target, need)) {
      void fetchNextPage()
    }
  }, [data, active, isError, isFetching, hasNextPage, pool.length, need, target, fetchNextPage])

  return { covers, rotating, onCoverError, active, enabled, suspended, paused }
}
