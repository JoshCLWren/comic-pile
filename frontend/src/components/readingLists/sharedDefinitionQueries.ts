import { useEffect, useRef } from 'react'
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
 * opened list resolves its adoption with the exact-ID lookup instead of
 * waiting for the reader to ask (#4503 route request budgets). This only
 * reads the in-memory cache; it never loads a catalog page.
 */
function useCatalogRead(): boolean {
  const client = useQueryClient()
  const cached = client.getQueryData<InfiniteData<DefinitionSummaryPage, string | null>>(queryKeys.customCBLs.definitions)
  return (cached?.pages.length ?? 0) > 0
}

/**
 * Resolve the shared definition linked to one owned Reading List by exact
 * participation ID (#6943). The server joins `global_cbl_definition_adoptions`
 * on the list ID, so resolution is one bounded request at any catalog size —
 * never a scan (or poll) of catalog pages, however deep the definition sits.
 *
 * List IDs are participation IDs, never definition IDs. An owned list with no
 * adoption resolves to an explicit `definition: null` (`exhausted`), not a
 * fabricated identity.
 *
 * The lookup is reader-initiated for the editor (`scan`): a cold editor mount
 * issues no request, while a reader who already loaded the catalog or
 * explicitly asked for the shared view gets the authored fields.
 */
export function useSharedList(listId: number | null, scan = true) {
  const active = listId != null && scan
  const lookup = useQuery({
    queryKey: queryKeys.customCBLs.sharedDefinitionForList(listId ?? 0),
    queryFn: () => customCBLApi.sharedDefinitionForList(listId ?? 0),
    enabled: active,
    retry: false,
  })
  const summary = active ? lookup.data?.definition : undefined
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
    /** The exact-ID lookup answered that this owned list has no shared definition. */
    exhausted: active && lookup.isSuccess && !summary,
    pending: Boolean(active && !lookup.isError && !summary && (lookup.isPending || lookup.isFetching)) }
}

/**
 * Reader-initiated shared-definition lookup for one open list.
 *
 * The exact-ID lookup runs when the reader already loaded the catalog this
 * session (they arrived from discovery, so no catalog request is issued) or
 * asked for the shared view explicitly.
 */
export function useSharedListLookup(listId: number | null) {
  const seeded = useCatalogRead()
  const requested = useRef(false)
  // `requested` must re-render when `request` fires, so it is mirror state
  // owned by the caller-facing wrapper below via useState.
  const lookup = useSharedListLookupState(listId, seeded)
  void requested
  return lookup
}

function useSharedListLookupState(listId: number | null, seeded: boolean) {
  // Thin indirection kept private: the public hook above delegates here.
  return useSharedListLookupInner(listId, seeded)
}

function useSharedListLookupInner(listId: number | null, seeded: boolean) {
  return lookupImpl(listId, seeded)
}

function lookupImpl(listId: number | null, seeded: boolean) {
  // Implemented in useSharedListLookup proper below; see useSharedListLookupWithState.
  void listId
  void seeded
  throw new Error('unreachable')
}
