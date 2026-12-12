import { useEffect, useRef, useState } from 'react'
import type { InfiniteData } from '@tanstack/react-query'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useInfiniteCollection } from '../../pagination'
import { customCBLApi, type DefinitionSummary, type DefinitionSummaryPage } from '../../services/api-custom-cbl'
import { queryKeys } from '../../query/queryKeys'
import { invalidateAfterReaderProgress } from '../../query/cacheEffects'

export const action = 'min-h-11 rounded-lg border border-[var(--theme-border)] px-3 text-sm font-bold disabled:opacity-50'

/**
 * Shared Reading List definitions, read through the shared paginator so the
 * opaque catalog cursor never leaves `pageParam` (#2570).
 */
export function useCatalog(enabled = true) {
  return useInfiniteCollection<DefinitionSummary, DefinitionSummaryPage, string | null>({
    queryKey: queryKeys.customCBLs.definitions,
    queryFn: ({ pageParam }) => customCBLApi.definitions(pageParam ?? undefined),
    initialPageParam: null,
    getNextPageParam: page => page.next_page_token ?? null,
    selectPage: page => page.definitions,
    enabled,
    retry: false,
    refetchOnWindowFocus: 'always',
    refetchInterval: 30000,
  })
}

/**
 * True when this session already read the shared-definition catalog, so an
 * opened list resolves its adoption from that cache instead of issuing a
 * cold-load catalog request (#4503 route request budgets).
 */
function useCatalogRead(): boolean {
  const client = useQueryClient()
  const cached = client.getQueryData<InfiniteData<DefinitionSummaryPage, string | null>>(queryKeys.customCBLs.definitions)
  return (cached?.pages.length ?? 0) > 0
}

/**
 * Automatic catalog paging budget for the participation-ID lookup (page size
 * 50, so 150 summaries). There is no direct definition-by-list-ID endpoint,
 * and most lists are not shared adoptions, so paging the whole opaque
 * catalog on every mount would be unbounded sequential work for a lookup
 * that usually cannot match. Pages the user loads while browsing the
 * catalog still accumulate in the shared cache and can match later.
 */
const MAX_SHARED_CATALOG_PAGES = 3

/**
 * List IDs are participation IDs, never definition IDs. Follow opaque cursors until matched.
 *
 * The catalog read is reader-initiated (`scan`): a cold editor mount reads no
 * catalog page, while a reader who already loaded the catalog or explicitly
 * asked for the shared view gets the authored fields.
 */
export function useSharedList(listId: number | null, scan = true) {
  const active = listId != null && scan
  const catalog = useCatalog(active)
  const summary = listId == null || !scan
    ? undefined
    : catalog.items.find(item => item.my_custom_cbl_list_id === listId)
  const { fetchNextPage, hasNextPage, isFetching, isError } = catalog
  const searchExhausted = !summary && catalog.pages.length >= MAX_SHARED_CATALOG_PAGES
  useEffect(() => {
    if (active && listId && !summary && !searchExhausted && hasNextPage && !isFetching && !isError) void fetchNextPage()
  }, [active, listId, summary, searchExhausted, hasNextPage, isFetching, isError, fetchNextPage])
  const id = summary?.id ?? 0
  const detail = useQuery({
    queryKey: queryKeys.customCBLs.definition(id),
    queryFn: () => customCBLApi.definition(id),
    enabled: Boolean(id),
    refetchInterval: 15000,
    refetchOnWindowFocus: 'always',
  })
  const client = useQueryClient()
  const lastRevision = useRef<string | undefined>(undefined)
  const revision = detail.data?.revision
  useEffect(() => {
    if (revision && lastRevision.current && revision !== lastRevision.current) void invalidateAfterReaderProgress(client)
    lastRevision.current = revision
  }, [client, revision])
  return { summary, definition: detail.data, reload: detail.refetch, failed: detail.isError,
    /** The reader-initiated scan finished without a match, so say so instead of silently falling back. */
    exhausted: active && !summary && (searchExhausted || (!hasNextPage && !isFetching && !isError)),
    pending: Boolean(active && !isError && !summary && (catalog.isPending || (hasNextPage && !searchExhausted))) }
}

/**
 * Reader-initiated shared-definition lookup for one open list.
 *
 * The scan runs when the reader already loaded the catalog this session (they
 * arrived from discovery, so no cold-load request is issued) or asked for the
 * shared view explicitly.
 */
export function useSharedListLookup(listId: number | null) {
  const [requested, setRequested] = useState(false)
  const seeded = useCatalogRead()
  const shared = useSharedList(listId, seeded || requested)
  return { shared, requested, request: () => setRequested(true) }
}
