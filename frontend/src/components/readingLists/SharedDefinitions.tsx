import { useState } from 'react'
import { Link } from 'react-router-dom'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { customCBLApi, type DefinitionSummary } from '../../services/api-custom-cbl'
import { invalidateAfterReaderProgress } from '../../query/cacheEffects'
import { getApiErrorDetail, getApiErrorStatus } from '../../utils/apiError'
import { displayCblSourceTitle } from '../../utils/cblSourceDisplay'
import { action, useCatalog } from './sharedDefinitionQueries'

interface SharedDefinitionSource {
  id: number
  name: string | null
  source_path?: string | null
}

interface SharedDefinitionsProps {
  discoveryQuery?: string
  position?: string
  sources?: readonly SharedDefinitionSource[]
  includeMine?: boolean
}

/**
 * Render shared definition catalog rows as list items owned by the surrounding
 * result list. Discover uses this directly so shared orders are first-class
 * catalog results instead of an expanded panel above the catalog (#7355).
 */
export function SharedDefinitionResults({ catalog, discoveryQuery, position, sources = [], framed = true }: {
  catalog: ReturnType<typeof useCatalog>
  discoveryQuery?: string
  position?: string
  sources?: readonly SharedDefinitionSource[]
  framed?: boolean
}) {
  const client = useQueryClient()
  const change = useMutation({
    mutationFn: async (item: DefinitionSummary) => {
      if (item.my_adoption_id == null) {
        // A live authored original already belongs to the reader; adopting it
        // would create a duplicate personal list (#7355).
        if (item.is_authority && item.my_custom_cbl_list_id != null) return
        await customCBLApi.adopt(item.id)
      } else {
        await customCBLApi.removeAdoption(item.id, item.my_adoption_id)
      }
    },
    onSuccess: () => invalidateAfterReaderProgress(client),
  })
  const duplicateSourceMessage = 'This source is already in your Reading Lists.'
  const duplicateSource = change.variables != null && change.variables.my_adoption_id == null &&
    getApiErrorStatus(change.error) === 409 &&
    getApiErrorDetail(change.error) === duplicateSourceMessage
  const items = catalog.items
  // Reader-facing source titles only: strip metadata tags, file extensions and
  // stored paths just like the catalog browser does.
  const sourceTitles = new Map<number, string>()
  for (const source of sources) {
    const title = displayCblSourceTitle(source.name, source.source_path ?? '')
    if (title) sourceTitles.set(source.id, title)
  }
  const sourceLinkTitle = (item: DefinitionSummary) => {
    if (item.source_cbl_source_list_id == null) return 'View original source'
    return sourceTitles.get(item.source_cbl_source_list_id)
      ?? displayCblSourceTitle(null, item.source_path ?? '')
      ?? 'View original source'
  }
  const rowClass = framed
    ? 'rounded-xl border border-[var(--theme-border)] p-3'
    : 'border-t border-[var(--theme-border)] py-2'
  return <>
    {catalog.isError && <li><button className={action} onClick={() => void catalog.refetch()}>Retry shared lists</button></li>}
    {catalog.isSuccess && !items.length && <li>{discoveryQuery ? 'No matching shared lists.' : 'No shared lists yet.'}</li>}
    {change.isError && <li role="alert">{duplicateSource ? duplicateSourceMessage : 'Could not change your adoption. Try again.'}</li>}
    {items.map(item => {
      // A live original is already the reader's: no Adopt action that would
      // fork a duplicate list (#7355).
      const ownsLiveOriginal = item.is_authority && item.my_adoption_id == null && item.my_custom_cbl_list_id != null
      return <li key={item.id} className={rowClass}>
        <article aria-label={item.name} className="flex flex-wrap items-center gap-3">
          <div className="min-w-0 flex-1 break-words"><h3 className="font-bold">{item.name}</h3>
            {position && item.source_cbl_source_list_id != null && (
              <p className="text-sm">Based on <Link className="underline" to={`${position}&list=${item.source_cbl_source_list_id}`}>{sourceLinkTitle(item)}</Link></p>
            )}
            <p className="text-sm">{ownsLiveOriginal ? 'Created by you' : `Template default: ${item.mode} · ${item.entry_count} entries · ${item.my_adoption_id == null ? 'Not adopted' : `Adopted · ${item.my_resolved_entry_count} mapped · ${item.my_unresolved_reference_count} unresolved`}`}</p>
          </div>
          {item.my_custom_cbl_list_id != null && (
            <Link
              className="inline-flex min-h-11 shrink-0 items-center justify-center rounded-xl bg-[var(--theme-continuity-accent)] px-4 text-sm font-black text-[var(--theme-primary-action-text)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
              to={`/reading-lists/${item.my_custom_cbl_list_id}`}
            >
              Open my list
            </Link>
          )}
          {!ownsLiveOriginal && <button className={action} disabled={change.isPending} onClick={() => change.mutate(item)}>{item.my_adoption_id == null ? 'Adopt' : 'Remove my adoption'}</button>}
        </article>
      </li>
    })}
    {catalog.hasNextPage && <li><button className={action} disabled={catalog.isFetching} onClick={() => void catalog.fetchNextPage()}>More shared lists</button></li>}
  </>
}

/**
 * Discovery of shared Reading List definitions outside Discover.
 *
 * The catalog read is reader-initiated: a discovery query opens the section,
 * and elsewhere it starts collapsed so browsing a page does not issue the
 * shared-definitions request on cold load (#4503 route request budgets).
 */
export function SharedDefinitions({ discoveryQuery, position, sources = [], includeMine = false }: SharedDefinitionsProps) {
  const [open, setOpen] = useState(discoveryQuery !== undefined)
  const catalog = useCatalog(open, discoveryQuery, includeMine)
  return <section aria-label="Shared Reading Lists" className="surface-panel space-y-2 rounded-xl p-3">
    <div className="flex flex-wrap items-center justify-between gap-2">
      <h2 className="font-bold">Shared Reading Lists</h2>
      <button className={action} type="button" aria-expanded={open} onClick={() => setOpen((value) => !value)}>
        {open ? 'Hide shared lists' : 'Show shared lists'}
      </button>
    </div>
    <p className="text-sm text-[var(--theme-text-muted)]">Adopt a shared order with your own progress. Removing your adoption leaves the definition and other readers intact.</p>
    {open && <ul className="space-y-2"><SharedDefinitionResults catalog={catalog} discoveryQuery={discoveryQuery} position={position} sources={sources} framed={false} /></ul>}
  </section>
}
