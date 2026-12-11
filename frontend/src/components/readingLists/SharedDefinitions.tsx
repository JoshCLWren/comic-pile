import { useEffect, useRef } from 'react'
import { Link } from 'react-router-dom'
import { useInfiniteQuery, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { customCBLApi, type DefinitionSummary } from '../../services/api-custom-cbl'
import { queryKeys } from '../../query/queryKeys'
import { invalidateAfterReaderProgress } from '../../query/cacheEffects'

export const action = 'min-h-11 rounded-lg border border-[var(--theme-border)] px-3 text-sm font-bold disabled:opacity-50'

function useCatalog(enabled = true) {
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

/** List IDs are participation IDs, never definition IDs. Follow opaque cursors until matched. */
export function useSharedList(listId: number | null) {
  const catalog = useCatalog(listId != null)
  const summary = listId ? catalog.data?.pages.flatMap(page => page.definitions).find(item => item.my_custom_cbl_list_id === listId) : undefined
  const { fetchNextPage, hasNextPage, isFetching, isError } = catalog
  useEffect(() => {
    if (listId && !summary && hasNextPage && !isFetching && !isError) void fetchNextPage()
  }, [listId, summary, hasNextPage, isFetching, isError, fetchNextPage])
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
    pending: Boolean(listId && !isError && !summary && (catalog.isPending || hasNextPage)) }
}

export function SharedDefinitions() {
  const catalog = useCatalog()
  const client = useQueryClient()
  const change = useMutation({
    mutationFn: async (item: DefinitionSummary) => {
      if (item.my_adoption_id == null) await customCBLApi.adopt(item.id)
      else await customCBLApi.removeAdoption(item.id, item.my_adoption_id)
    },
    onSuccess: () => invalidateAfterReaderProgress(client),
  })
  const items = catalog.data?.pages.flatMap(page => page.definitions) ?? []
  return <section aria-label="Shared Reading Lists" className="surface-panel space-y-2 rounded-xl p-3">
    <h2 className="font-bold">Shared Reading Lists</h2>
    <p className="text-sm text-[var(--theme-text-muted)]">Adopt a shared order with your own progress. Removing your adoption leaves the definition and other readers intact.</p>
    {catalog.isError && <button className={action} onClick={() => void catalog.refetch()}>Retry shared lists</button>}
    {catalog.isSuccess && !items.length && <p>No shared lists yet.</p>}
    {change.isError && <p role="alert">Could not change your adoption. Try again.</p>}
    {items.map(item => <article key={item.id} aria-label={item.name} className="flex flex-wrap items-center gap-3 border-t border-[var(--theme-border)] py-2">
      <div className="min-w-0 flex-1 break-words"><h3 className="font-bold">{item.name}</h3>
        <p className="text-sm">{item.mode} · {item.entry_count} entries · {item.my_adoption_id == null ? 'Not adopted' : `Adopted · ${item.my_resolved_entry_count} mapped · ${item.my_unresolved_reference_count} unresolved`}</p>
      </div>
      {item.my_custom_cbl_list_id != null && <Link className="underline" to={`/reading-lists/${item.my_custom_cbl_list_id}`}>Open my list</Link>}
      <button className={action} disabled={change.isPending} onClick={() => change.mutate(item)}>{item.my_adoption_id == null ? 'Adopt' : 'Remove my adoption'}</button>
    </article>)}
    {catalog.hasNextPage && <button className={action} disabled={catalog.isFetching} onClick={() => void catalog.fetchNextPage()}>More shared lists</button>}
  </section>
}
