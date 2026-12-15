import { useCallback, useEffect, useMemo, useState, useSyncExternalStore } from 'react'
import { useQueryClient, type InfiniteData } from '@tanstack/react-query'
import { createNativeV2Client, type CoverPoolResponse } from '../generated/nativeV2Client'
import { defaultHttpClient } from '../services/httpClient'
import { useInfiniteCollection } from '../pagination/useInfiniteCollection'
import { queryKeys } from '../query/queryKeys'
import { coverUrlForDisplay } from '../utils/coverImageSource'
import { AMBIENT_CANVAS_MAX_TILES, type AmbientCoverReference } from '../components/AmbientCoverCanvas'

import { useAmbientRotation } from './useAmbientRotation'

const client = createNativeV2Client(defaultHttpClient())
// Eight normal pages would fill three maximum-size walls. Allow extra pages
// for individual failed loads, but stop even on a stream of bad cursors/art.
const MAX_PAGES = 16
const PAGE_SIZE = 24

export interface AmbientControls {
  /** Current authenticated reader, never sent as a request parameter. */
  ownerId: number
  enabled?: boolean
  suspended?: boolean
  paused?: boolean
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
    for (const item of page.items) {
      const src = coverUrlForDisplay(item.image_url?.trim(), 'compact')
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
  { ownerId, enabled = true, suspended = false, paused = false }: AmbientControls,
) {
  const isHidden = useSyncExternalStore(subscribe, hidden, () => true)
  const target = Math.min(tileCount, AMBIENT_CANVAS_MAX_TILES)
  const active = enabled && ownerId > 0 && !suspended && !paused && !isHidden && target > 0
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
    queryFn: ({ pageParam }) => {
      const pages = cache.getQueryData<InfiniteData<CoverPoolResponse>>(queryKey)?.pages
      const count = pageParam && pages ? usable(pages, failed).length : 0
      return client.coverPool({
        query: {
          limit: Math.min(PAGE_SIZE, Math.max(1, Math.max(target, need) - count)),
          page_token: pageParam ?? undefined,
        },
      })
    },
    selectPage: page => page.items,
    getNextPageParam: (page, pages) => pages.length < MAX_PAGES ? page.next_page_token : null,
    staleTime: Infinity,
    retry: false,
    refetchOnWindowFocus: false,
  })
  const pool = useMemo(() => usable(data?.pages ?? [], failed), [data, failed])
  const { covers, need, rotating } = useAmbientRotation(pool, target, active, !!hasNextPage && !isError)
  useEffect(() => {
    if (active && !hidden() && !isError && !isFetching && hasNextPage && pool.length < Math.max(target, need)) {
      void fetchNextPage()
    }
  }, [data, active, isError, isFetching, hasNextPage, pool.length, need, target, fetchNextPage])

  return { covers, rotating, onCoverError, active, enabled, suspended, paused }
}
