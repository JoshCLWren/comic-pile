import { useEffect, useRef } from 'react'
import { useInfiniteQuery, useQuery, useQueryClient } from '@tanstack/react-query'
import { customCBLApi } from '../../services/api-custom-cbl'
import { queryKeys } from '../../query/queryKeys'
import { invalidateAfterReaderProgress } from '../../query/cacheEffects'

export const action = 'min-h-11 rounded-lg border border-[var(--theme-border)] px-3 text-sm font-bold disabled:opacity-50'

export function useCatalog(enabled = true) {
  return useInfiniteQuery({
    queryKey: queryKeys.customCBLs.definitions,
    queryFn: ({ pageParam }) => customCBLApi.definitions(pageParam || undefined),
    initialPageParam: '',
    getNextPageParam: page => page.next_page_token ?? undefined,
    enabled,
    retry: false,
    refetchOnWindowFocus: 'always',
    refetchInterval: 30000,
  })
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

/** List IDs are participation IDs, never definition IDs. Follow opaque cursors until matched. */
export function useSharedList(listId: number | null) {
  const catalog = useCatalog(listId != null)
  const summary = listId ? catalog.data?.pages.flatMap(page => page.definitions).find(item => item.my_custom_cbl_list_id === listId) : undefined
  const { fetchNextPage, hasNextPage, isFetching, isError } = catalog
  const searchExhausted = !summary && (catalog.data?.pages.length ?? 0) >= MAX_SHARED_CATALOG_PAGES
  useEffect(() => {
    if (listId && !summary && !searchExhausted && hasNextPage && !isFetching && !isError) void fetchNextPage()
  }, [listId, summary, searchExhausted, hasNextPage, isFetching, isError, fetchNextPage])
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
    pending: Boolean(listId && !isError && !summary && (catalog.isPending || (hasNextPage && !searchExhausted))) }
}
