import { useCallback, useMemo, useState } from 'react'
import { useQueries, useQuery } from '@tanstack/react-query'
import {
  creatorsApi as defaultCreatorsApi,
  type CreatorShowcasePageParams,
  type CreatorShowcaseResponse,
} from '../services/api-creators'
import { queryKeys } from '../query/queryKeys'
import { creatorAreaFocusRefetch, creatorAreaRefetchOnMount, versionDecidesCreatorAreas } from '../query/creatorVersionFreshness'
import { useSameItems } from './useSameItems'

export interface CreatorShowcaseApi {
  getShowcase: (
    params?: CreatorShowcasePageParams,
    options?: { signal?: AbortSignal },
  ) => Promise<CreatorShowcaseResponse>
}

/** Pages kept for previous/next across page boundaries (bounded history). */
const SHOWCASE_RETAINED_PAGES = 3

export interface CreatorShowcaseTraversal {
  /** Scenes of the retained pages in traversal order, with the first page's fallback. */
  data: CreatorShowcaseResponse | undefined
  /** Changes when a new exhibition (a new seed) replaces the current one. */
  exhibition: number | undefined
  /** The last retained page has loaded and the exhibition has another page. */
  hasMore: boolean
  /** A page is being fetched (the next page, or a new exhibition). */
  isLoading: boolean
  /** True when the whole exhibition fits on its first page. */
  isSinglePage: boolean
  /** Fetch the next page; a no-op while one is loading or when none is left. */
  loadMore: () => void
  /** Start a new exhibition with a fresh seed, keeping the old one visible meanwhile. */
  restart: () => void
}

interface PageWindow {
  /** The exhibition (first-page seed) these tokens belong to. */
  exhibition: number | undefined
  /** Whether the first page is still inside the retained window. */
  firstRetained: boolean
  /** Cursors of the later pages in the window, oldest first. */
  tokens: string[]
}

const SHOWCASE_QUERY = {
  refetchOnReconnect: false,
  retry: false,
} as const

/** TanStack measures staleTime from dataUpdatedAt, not from the current render. */
function untilLocalMidnight({ state }: { state: { dataUpdatedAt: number } }): number {
  if (!state.dataUpdatedAt) return 0
  const midnight = new Date(state.dataUpdatedAt)
  midnight.setHours(24, 0, 0, 0)
  return midnight.getTime() - state.dataUpdatedAt
}

/**
 * Walk the seeded creator showcase traversal (#6867, #6869).
 *
 * The first page lives on the auth-scoped `creators.showcase` key with an
 * expiry at the next local midnight, so same-day visits reuse it and effects that
 * invalidate the showcase still apply. Later pages are fetched only when
 * `loadMore` asks for them (the slideshow does so at the end of the loaded
 * scenes), each on its own cursor key, and at most
 * `SHOWCASE_RETAINED_PAGES` pages stay in the window. `restart` refetches the
 * first page, which starts a new exhibition with a new seed while the current
 * scenes stay on screen. There is no polling.
 */
export function useCreatorShowcase(
  api?: CreatorShowcaseApi,
  options: { enabled?: boolean } = {},
): CreatorShowcaseTraversal {
  const creatorsApi = api ?? defaultCreatorsApi
  const enabled = options.enabled ?? true
  const first = useQuery<CreatorShowcaseResponse>({
    queryKey: queryKeys.creators.showcase(),
    queryFn: ({ signal }) => creatorsApi.getShowcase({}, { signal }),
    enabled,
    gcTime: Infinity,
    ...SHOWCASE_QUERY,
    staleTime: versionDecidesCreatorAreas() ? Infinity : untilLocalMidnight,
    refetchOnMount: creatorAreaRefetchOnMount(),
    refetchOnWindowFocus: creatorAreaFocusRefetch(),
    refetchInterval: false,
  })
  const exhibition = first.data?.seed
  const [windowState, setWindowState] = useState<PageWindow>({
    exhibition: undefined,
    firstRetained: true,
    tokens: [],
  })
  // A new exhibition starts a fresh window; tokens of an old seed never mix in.
  const pageWindow = useMemo<PageWindow>(
    () =>
      windowState.exhibition === exhibition
        ? windowState
        : { exhibition, firstRetained: true, tokens: [] },
    [windowState, exhibition],
  )

  const pages = useQueries({
    queries: pageWindow.tokens.map((token) => ({
      queryKey: queryKeys.creators.showcasePage(token),
      queryFn: ({ signal }) => creatorsApi.getShowcase({ pageToken: token }, { signal }),
      enabled,
      ...SHOWCASE_QUERY,
      staleTime: versionDecidesCreatorAreas() ? Infinity : untilLocalMidnight,
      refetchOnWindowFocus: creatorAreaFocusRefetch(),
    })),
  })

  const retained = useSameItems<CreatorShowcaseResponse | undefined>([
    ...(pageWindow.firstRetained ? [first.data] : []),
    ...pages.map((page) => page.data),
  ])
  const last = pages.length > 0 ? pages[pages.length - 1] : undefined
  const lastLoading = last ? last.isPending && !last.isError : false
  const lastData = last ? last.data : first.data
  // A failed page ends the exhibition: the slideshow restarts instead of stalling.
  const nextToken = last?.isError ? null : (lastData?.next_page_token ?? null)
  const hasMore = Boolean(lastData) && !lastLoading && nextToken !== null
  const isLoading = lastLoading || first.isFetching

  const data = useMemo<CreatorShowcaseResponse | undefined>(() => {
    if (!first.data) return undefined
    const scenes = retained.flatMap((page) => page?.scenes ?? [])
    return { ...first.data, scenes }
  }, [first.data, retained])

  const loadMore = useCallback(() => {
    if (!hasMore || nextToken === null) return
    setWindowState(() => {
      const tokens = [...pageWindow.tokens, nextToken]
      let firstRetained = pageWindow.firstRetained
      while ((firstRetained ? 1 : 0) + tokens.length > SHOWCASE_RETAINED_PAGES) {
        if (firstRetained) firstRetained = false
        else tokens.shift()
      }
      return { exhibition: pageWindow.exhibition, firstRetained, tokens }
    })
  }, [hasMore, nextToken, pageWindow])

  const refetchFirst = first.refetch
  const restart = useCallback(() => {
    if (first.isFetching) return
    void refetchFirst()
  }, [first.isFetching, refetchFirst])

  return {
    data,
    exhibition,
    hasMore,
    isLoading,
    isSinglePage: Boolean(first.data) && !first.data?.next_page_token,
    loadMore,
    restart,
  }
}
