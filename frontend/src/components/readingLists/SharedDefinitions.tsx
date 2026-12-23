import { useState } from 'react'
import { Link } from 'react-router-dom'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { customCBLApi, type DefinitionSummary } from '../../services/api-custom-cbl'
import { invalidateAfterReaderProgress } from '../../query/cacheEffects'
import { recoverAmbiguousAdoption } from '../../utils/cblAdoptionErrors'
import { displayCblSourceTitle, sharedDefinitionTitle } from '../../utils/cblSourceDisplay'
import { action, useCatalog } from './sharedDefinitionQueries'
import { SharedDefinitionPreviewModal } from './SharedDefinitionPreviewModal'
import {
  livePersonalListId,
  sharedDefinitionRelationship,
  sharedOrderModeLabel,
} from './sharedDefinitionDisplay'

const primaryLink = 'inline-flex min-h-11 shrink-0 items-center justify-center rounded-xl bg-[var(--theme-continuity-accent)] px-4 text-sm font-black text-[var(--theme-primary-action-text)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]'

/**
 * Discovery of shared Reading List definitions.
 *
 * The catalog read is reader-initiated: browsing a page must not issue the
 * shared-definitions request on cold load (#4503 route request budgets). An
 * embedded Discover panel starts collapsed (#7355 / A2) and opens on request;
 * elsewhere a discovery query opens it and `embedded` only chooses the wrapper
 * chrome.
 */
export function SharedDefinitions({ discoveryQuery, position, sources = [], includeMine = false, embedded = false, onIncludeMine }: {
  discoveryQuery?: string
  position?: string
  sources?: readonly { id: number; name: string | null; source_path?: string | null }[]
  includeMine?: boolean
  embedded?: boolean
  /** Reveal the caller's followed and authored orders from an empty result. */
  onIncludeMine?: () => void
}) {
  const [open, setOpen] = useState(!embedded && discoveryQuery !== undefined)
  const [previewItem, setPreviewItem] = useState<DefinitionSummary | null>(null)
  const [addedLists, setAddedLists] = useState<Record<number, number>>({})
  const catalog = useCatalog(open, discoveryQuery, includeMine)
  const client = useQueryClient()
  const adopt = useMutation({
    mutationFn: async (item: DefinitionSummary) => {
      if (item.my_adoption_id != null) {
        await customCBLApi.removeAdoption(item.id, item.my_adoption_id)
        return null
      }
      // A live authored original already belongs to the reader; adopting it
      // would create a duplicate personal list (#7355).
      if (item.is_authority && item.my_custom_cbl_list_id != null) return null
      const result = await recoverAmbiguousAdoption(() => customCBLApi.adopt(item.id))
      if (livePersonalListId(result.custom_cbl_list_id) === null) {
        throw new Error('The server did not return the new Reading List ID.')
      }
      return result
    },
    onSuccess: async (result, item) => {
      if (result !== null) {
        const listId = livePersonalListId(result.custom_cbl_list_id)
        if (listId !== null) {
          setAddedLists((current) => ({ ...current, [item.id]: listId }))
        }
      }
      await invalidateAfterReaderProgress(client)
    },
  })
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
  const openPreview = (item: DefinitionSummary) => {
    if (adopt.isPending) return
    adopt.reset()
    setPreviewItem(item)
  }
  // Embedded Discover already owns the page heading, so the shared panel is a
  // subsection there instead of a second catalog-level h2 (#7355 / A2).
  const Heading = embedded ? 'h3' : 'h2'
  return <>
    <section
      aria-label="Shared Reading Lists"
      className={embedded ? 'space-y-2' : 'surface-panel space-y-2 rounded-xl p-3'}
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <Heading className={embedded ? 'text-base font-bold' : 'font-bold'}>Shared Reading Lists</Heading>
        <button className={action} type="button" aria-expanded={open} onClick={() => setOpen((value) => !value)}>
          {open ? 'Hide shared lists' : 'Show shared lists'}
        </button>
      </div>
      <p className="text-sm text-[var(--theme-text-muted)]">Preview a shared order before adding it to your Reading Lists. Manage or remove a list from its own page.</p>
      {open && catalog.isPending && <p role="status" className="text-sm text-[var(--theme-text-muted)]">Loading shared lists…</p>}
      {open && catalog.isError && <button className={action} onClick={() => void catalog.refetch()}>Retry shared lists</button>}
      {open && catalog.isSuccess && !items.length && (
        <p>
          {includeMine
            ? discoveryQuery
              ? `No shared lists match “${discoveryQuery}”, even with your lists included.`
              : 'No shared lists yet, even with your lists included.'
            : discoveryQuery
              ? 'No matching shared lists.'
              : 'No shared lists yet.'}
        </p>
      )}
      {open && catalog.isSuccess && !items.length && !includeMine && onIncludeMine && (
        <button className={action} type="button" onClick={onIncludeMine}>Include my lists</button>
      )}
      {open && items.map(item => {
        const addedListId = addedLists[item.id] ?? null
        const relationship = sharedDefinitionRelationship(item)
        const personalListId = addedListId ?? relationship.personalListId
        const issueCount = `${item.entry_count} ${item.entry_count === 1 ? 'issue' : 'issues'}`
        const { title, context } = sharedDefinitionTitle(item)
        return <article key={item.id} aria-label={context ? `${title} · ${context}` : title} className="flex flex-wrap items-center gap-3 border-t border-[var(--theme-border)] py-2">
          <div className="min-w-0 flex-1 break-words">
            <h3 className="font-bold">{title}</h3>
            {context && <p className="text-sm text-[var(--theme-text-muted)]">{context}</p>}
            {position && item.source_cbl_source_list_id != null && (
              <p className="text-sm">Based on <Link className="underline" to={`${position}&list=${item.source_cbl_source_list_id}`}>{sourceLinkTitle(item)}</Link></p>
            )}
            <p className="text-sm">{sharedOrderModeLabel(item.mode)} · {issueCount}</p>
            {addedListId !== null && <p className="text-sm font-bold text-[var(--theme-success)]">Added to Following</p>}
            {addedListId === null && relationship.kind === 'following' && <p className="text-sm font-bold">Following</p>}
            {addedListId === null && relationship.kind === 'authored' && <p className="text-sm font-bold">Created by you</p>}
            {addedListId === null && relationship.kind === 'unresolved' && <p className="text-sm text-[var(--theme-text-muted)]">Checking your Reading Lists…</p>}
          </div>
          {personalListId !== null && (
            <Link className={primaryLink} to={`/reading-lists/${personalListId}`}>
              Open my list
            </Link>
          )}
          {addedListId === null && relationship.kind === 'unfollowed' && (
            <button type="button" className={action} disabled={adopt.isPending} onClick={() => openPreview(item)}>
              Preview
            </button>
          )}
          {addedListId === null && relationship.kind === 'authored' && (
            <button type="button" className={action} disabled={adopt.isPending} onClick={() => openPreview(item)}>
              View details
            </button>
          )}
        </article>
      })}
      {open && catalog.hasNextPage && <button className={action} disabled={catalog.isFetching} onClick={() => void catalog.fetchNextPage()}>More shared lists</button>}
    </section>
    {previewItem && (
      <SharedDefinitionPreviewModal
        key={previewItem.id}
        item={previewItem}
        position={position}
        addedListId={addedLists[previewItem.id] ?? null}
        isAdopting={adopt.isPending}
        adoptError={adopt.variables?.id === previewItem.id ? adopt.error : null}
        onAdopt={(item) => adopt.mutate(item)}
        onClose={() => {
          if (!adopt.isPending) setPreviewItem(null)
        }}
        onRefresh={() => void catalog.refetch()}
      />
    )}
  </>
}
