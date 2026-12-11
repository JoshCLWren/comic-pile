import { useMemo, useState } from 'react'
import { Link, useNavigate, useParams } from 'react-router-dom'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import ContainerQueueActions from '../components/ContainerQueueActions'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import { customCBLApi } from '../services/api-custom-cbl'
import { globalCblApi } from '../services/api-global-cbl'
import { queryKeys } from '../query/queryKeys'
import { invalidateAfterGlobalCblDefinitionMutation } from '../query/globalCblEffects'
import { ReadingListIndexGallery } from '../components/readingLists/ReadingListIndexGallery'
import { getApiErrorStatus } from '../utils/apiError'
import { SharedDefinitionAuthoredOrder } from '../components/SharedDefinitionAuthoredOrder'

/** Route an owned rule's editor target into the existing Reading List authoring UI. */
function sharedEditErrorMessage(error: unknown): string {
  const status = getApiErrorStatus(error)
  if (status === 403) return 'You do not have permission to edit this shared definition.'
  if (status === 409) return 'This shared definition changed since you loaded it. Reload to review the latest revision before saving.'
  return error instanceof Error && error.message ? error.message : 'Unable to save shared definition.'
}

function SharedDefinitionEditor({ listId }: { listId: number }) {
  const queryClient = useQueryClient()
  const defsQuery = useQuery({
    queryKey: queryKeys.globalCblDefinitions.list(null),
    queryFn: () => globalCblApi.list({ page_size: 50 }),
  })
  const match = (defsQuery.data?.definitions ?? []).find((d) => d.my_custom_cbl_list_id === listId) ?? null
  const detailQuery = useQuery({
    queryKey: queryKeys.globalCblDefinitions.detail(match?.id ?? -1),
    queryFn: () => {
      // The id comes from the same list lookup that populates the query key; the
      // explicit guard makes the disabled/sentinel case fail instead of fetching
      // the sentinel id if the key and enabled logic ever drift apart.
      if (match == null) throw new Error('No shared definition matches this Reading List.')
      return globalCblApi.get(match.id)
    },
    enabled: match != null,
  })
  const definition = detailQuery.data ?? match
  const [name, setName] = useState<string | null>(null)
  const [description, setDescription] = useState<string | null>(null)
  const [mode, setMode] = useState<'strict' | 'loose' | null>(null)
  const [message, setMessage] = useState<string | null>(null)

  const save = useMutation({
    mutationFn: async () => {
      if (!definition) throw new Error('No shared definition loaded')
      return globalCblApi.edit(definition.id, {
        expected_revision: definition.revision,
        name: name ?? definition.name,
        description: description !== null ? description : definition.description ?? null,
        mode: mode ?? definition.mode,
      })
    },
    onSuccess: async (result) => {
      setMessage('Shared definition saved. Every adopter’s authored view will refresh.')
      setName(null)
      setDescription(null)
      setMode(null)
      await invalidateAfterGlobalCblDefinitionMutation(queryClient, {
        definitionId: result.definition.id,
        participationListId: listId,
      })
    },
    onError: (error) => setMessage(sharedEditErrorMessage(error)),
  })

  if (!match) return null
  const currentName = name ?? definition?.name ?? ''
  const currentDescription = description ?? definition?.description ?? ''
  const currentMode = mode ?? definition?.mode ?? 'strict'
  const isAuthority = definition?.is_authority ?? false

  return (
    <section className="surface-panel space-y-3 rounded-xl p-4" aria-label="Shared definition" data-testid="shared-definition-editor">
      <div>
        <p className="text-xs font-bold uppercase tracking-[0.18em] text-[var(--theme-text-muted)]">Shared definition</p>
        <h2 className="text-lg font-semibold text-[var(--theme-text-primary)]">Shared authored fields</h2>
        <p className="text-sm text-[var(--theme-text-muted)]">
          Edits here change the shared definition for every adopter. Personal skips, overlap choices, and reading history stay personal.
        </p>
      </div>
      {!isAuthority && (
        <p className="text-sm text-[var(--theme-text-muted)]" data-testid="shared-definition-readonly">
          You can view this shared definition, but only the definition authority can edit shared authored fields.
        </p>
      )}
      {message && <p role="status" className="text-sm text-[var(--theme-text-primary)]" data-testid="shared-definition-message">{message}</p>}
      <label className="block text-sm font-medium text-[var(--theme-text-primary)]">
        Shared name
        <input
          value={currentName}
          onChange={(e) => setName(e.target.value)}
          disabled={!isAuthority || save.isPending}
          className="mt-1 min-h-11 w-full rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 text-[var(--theme-text-primary)] disabled:opacity-50"
          data-testid="shared-definition-name"
        />
      </label>
      <label className="block text-sm font-medium text-[var(--theme-text-primary)]">
        Shared description
        <textarea
          value={currentDescription}
          onChange={(e) => setDescription(e.target.value)}
          disabled={!isAuthority || save.isPending}
          className="mt-1 min-h-24 w-full rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 py-2 text-[var(--theme-text-primary)] disabled:opacity-50"
          data-testid="shared-definition-description"
        />
      </label>
      <div className="space-y-1">
        <p className="text-sm font-medium text-[var(--theme-text-primary)]">Shared mode</p>
        <div className="flex gap-4 text-sm text-[var(--theme-text-primary)]">
          <label className="flex items-center gap-2">
            <input type="radio" name="shared-mode" checked={currentMode === 'strict'} onChange={() => setMode('strict')} disabled={!isAuthority || save.isPending} />
            Strict
          </label>
          <label className="flex items-center gap-2">
            <input type="radio" name="shared-mode" checked={currentMode === 'loose'} onChange={() => setMode('loose')} disabled={!isAuthority || save.isPending} />
            Loose
          </label>
        </div>
      </div>
      {detailQuery.data && <SharedDefinitionAuthoredOrder definition={detailQuery.data} />}
      <p className="text-xs text-[var(--theme-text-muted)]">
        Revision: <span data-testid="shared-definition-revision">{definition?.revision ?? '—'}</span>
      </p>
      {isAuthority && (
        <button
          type="button"
          onClick={() => { setMessage(null); save.mutate() }}
          disabled={save.isPending || !definition}
          className="min-h-11 rounded-lg border border-[var(--theme-primary-action)] px-4 py-2 text-sm font-bold text-[var(--theme-primary-action)] disabled:opacity-50"
          data-testid="shared-definition-save"
        >
          {save.isPending ? 'Saving shared definition…' : 'Save shared definition'}
        </button>
      )}
    </section>
  )
}

export default function ReadingListEditorPage() {
  const { id } = useParams<{ id: string }>()
  const navigate = useNavigate()
  const openList = (nextId: number) => navigate(`/reading-lists/${nextId}`)
  const listId = Number(id)
  const valid = Boolean(id && /^\d+$/.test(id) && Number.isSafeInteger(listId) && listId > 0)
  const listQuery = useQuery({
    queryKey: queryKeys.customCBLs.detail(listId),
    queryFn: () => customCBLApi.get(listId),
    enabled: valid,
  })
  const memberThreads = useMemo(() => {
    const entries = listQuery.data?.entries ?? []
    const byId = new Map<number, { id: number; title: string }>()
    for (const entry of entries) {
      if (entry.thread_id > 0 && !byId.has(entry.thread_id)) {
        byId.set(entry.thread_id, { id: entry.thread_id, title: entry.series_name })
      }
    }
    return Array.from(byId.values())
  }, [listQuery.data])

  if (id === undefined) {
    return (
      <div className="space-y-4 p-3 md:p-4">
        <h1 className="text-2xl font-bold text-[var(--theme-text-primary)]">Reading Lists</h1>
        <p className="text-sm text-[var(--theme-text-muted)]">Find, create, or reopen your saved Reading Lists, including lists not attached to a plan.</p>
        <ReadingListIndexGallery />
        <CustomCBLBuilder key="index" initiallyOpen onListSelected={openList} />
      </div>
    )
  }

  if (!valid) {
    return <p role="alert">Reading List not found.</p>
  }

  return (
    <div className="space-y-4 p-3 md:p-4">
      <Link to="/reading-lists" className="text-sm font-bold text-[var(--theme-text-primary)] underline">All Reading Lists</Link>
      <h1 className="text-2xl font-bold text-[var(--theme-text-primary)]">Edit Reading List</h1>
      {listQuery.data && (
        <ContainerQueueActions
          sourceKind="reading_list"
          sourceId={listId}
          sourceName={listQuery.data.name}
          memberThreads={memberThreads}
        />
      )}
      <SharedDefinitionEditor listId={listId} />
      <CustomCBLBuilder key={listId} initialListId={listId} lockListSelection onListSelected={openList} />
    </div>
  )
}
