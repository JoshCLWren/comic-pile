import { useMemo, useState } from 'react'
import { useMutation, useQuery, type QueryClient } from '@tanstack/react-query'
import { customCBLApi, type CustomCBL, type CustomCBLEntry, type ReadingListMode } from '../services/api-custom-cbl'
import { globalCblDefinitionsApi, type GlobalCblDefinitionDetail } from '../services/api-global-cbl-definitions'
import { invalidateAfterGlobalCblDefinitionEdit } from '../query/globalCblCacheEffects'
import { queryKeys } from '../query/queryKeys'
import {
  DEFAULT_MODE,
  describeSharedDefinitionSaveError,
  hasAuthoredChanges,
  normalizePositions,
} from '../components/customCBLBuilderHelpers'

/** One bounded discovery page; the service caps pages at 50. */
const DEFINITION_PAGE_SIZE = 50

export interface SharedCblDefinitionEditorParams {
  /** Whether the editor panel is open; shared lookups only run while it is. */
  open: boolean
  /** Exact owned list currently open in the editor, or null before a choice. */
  selectedId: number | null
  /** Draft name shown in the editor. */
  name: string
  /** Draft description shown in the editor. */
  description: string
  /** Draft reading mode shown in the editor. */
  mode: ReadingListMode
  /** Draft entries in their current order. */
  entries: CustomCBLEntry[]
  /** Server-backed list the draft started from, or null before the first load. */
  persisted: CustomCBL | null
  /** Query client used to revalidate caches after a shared edit. */
  queryClient: QueryClient
  /** Draft baseline setter, re-seeded from the server projection after a save. */
  setDraftBaseline: (list: CustomCBL | null) => void
  /** Draft name setter, re-seeded from the server projection after a save. */
  setName: (name: string) => void
  /** Draft description setter, re-seeded from the server projection after a save. */
  setDescription: (description: string) => void
  /** Draft mode setter, re-seeded from the server projection after a save. */
  setMode: (mode: ReadingListMode) => void
  /** Draft entries setter, re-seeded from the server projection after a save. */
  setEntries: (entries: CustomCBLEntry[]) => void
  /** Reader-facing status line shown after a shared edit. */
  onMessage: (message: string) => void
}

export interface SharedCblDefinitionEditorResult {
  /** Shared definition linked to the open list, once both reads have loaded. */
  linkedGlobalDefinition: GlobalCblDefinitionDetail | null
  /** True when the open list is linked to a shared definition at all. */
  hasLinkedGlobalDefinition: boolean
  /** True when the draft differs from the persisted list in authored fields. */
  authoredDirty: boolean
  /** True when saving must go through the shared-definition edit path. */
  isSharedSave: boolean
  /** True when the current reader may send a shared edit. */
  canEditSharedDefinition: boolean
  /** True while a shared edit is in flight. */
  isSaving: boolean
  /** True when the save button must stay disabled for a shared reason. */
  saveDisabled: boolean
  /** Reader-facing text for the last failed shared save, or null. */
  errorText: string | null
  /** Send the shared edit; unauthorized editors get an immediate message. */
  saveShared: () => void
}

/** Placeholder detail query used before a linked definition is known. */
function useSharedDefinitionDefinitionDetail(definitionId: number | null) {
  return useQuery({
    queryKey: definitionId === null ? queryKeys.globalCblDefinitions.detail(0) : queryKeys.globalCblDefinitions.detail(definitionId),
    queryFn: () => {
      if (definitionId === null) throw new Error('No shared definition is linked to this list.')
      return globalCblDefinitionsApi.get(definitionId)
    },
    enabled: definitionId !== null,
    staleTime: 30_000,
  })
}

/**
 * Editor state for one owned Reading List that is linked to a shared CBL
 * definition (#6291).
 *
 * The hook owns the two discovery reads, the revision-fenced save, and the
 * authored-versus-personal split. A successful shared edit revalidates the
 * definition and every adopter's authored projections, then re-seeds this
 * editor's draft from the server; readers without authority never reach the
 * API. Personal-only saves stay with the caller's own mutation.
 */
export function useSharedCblDefinitionEditor({
  open,
  selectedId,
  name,
  description,
  mode,
  entries,
  persisted,
  queryClient,
  setDraftBaseline,
  setName,
  setDescription,
  setMode,
  setEntries,
  onMessage,
}: SharedCblDefinitionEditorParams): SharedCblDefinitionEditorResult {
  const globalDefsQuery = useQuery({
    queryKey: queryKeys.globalCblDefinitions.list(DEFINITION_PAGE_SIZE, null),
    queryFn: () => globalCblDefinitionsApi.list({ pageSize: DEFINITION_PAGE_SIZE }),
    enabled: open && selectedId !== null,
    staleTime: 30_000,
  })
  const linkedGlobalDefinitionSummary = useMemo(
    () => (globalDefsQuery.data?.definitions ?? []).find((definition) => definition.my_custom_cbl_list_id === selectedId) ?? null,
    [globalDefsQuery.data, selectedId],
  )
  const globalDefDetailQuery = useSharedDefinitionDefinitionDetail(linkedGlobalDefinitionSummary?.id ?? null)
  const linkedGlobalDefinition = globalDefDetailQuery.data ?? null
  const [saveError, setSaveError] = useState<Error | null>(null)

  const saveMutation = useMutation({
    mutationFn: () => {
      if (!linkedGlobalDefinition) throw new Error('Shared definition not loaded.')
      if (!linkedGlobalDefinition.is_authority) throw new Error('Only the definition authority can edit shared authored fields.')
      return globalCblDefinitionsApi.edit(linkedGlobalDefinition.id, {
        expected_revision: linkedGlobalDefinition.revision,
        name: name.trim(),
        description: description.trim() ? description.trim() : null,
        mode,
        entries: entries.map((entry) => ({
          issue_id: entry.issue_id,
          is_checkpoint: Boolean(entry.is_checkpoint),
          checkpoint_target_issue_ids: entry.checkpoint_target_issue_ids ?? [],
          gate: entry.gate ?? 'none',
        })),
      })
    },
    onSuccess: async (result) => {
      setSaveError(null)
      // Revalidate the shared definition and every adopter's authored views;
      // personal skips, overlap choices and reading history stay server-side.
      await invalidateAfterGlobalCblDefinitionEdit(queryClient, linkedGlobalDefinition?.id ?? result.definition.id)
      // Re-seed this editor's draft from the fresh server projection, so the
      // reader keeps editing the authored state the server just persisted.
      if (selectedId) {
        const refreshed = await customCBLApi.get(selectedId)
        setDraftBaseline(refreshed)
        setName(refreshed.name)
        setDescription(refreshed.description ?? '')
        setEntries(normalizePositions(refreshed.entries))
        setMode(refreshed.mode ?? DEFAULT_MODE)
      }
      const adopters = result.propagated_adoption_count
      onMessage(
        `Shared definition saved. Updated ${adopters} adopter ${adopters === 1 ? 'list' : 'lists'}. Personal skips, overlap choices, and reading history were not changed.`,
      )
    },
    onError: (error: unknown) => setSaveError(error instanceof Error ? error : new Error('Unable to save shared definition.')),
  })

  const authoredDirty = useMemo(
    () => hasAuthoredChanges(name, description, mode, entries, persisted),
    [description, entries, mode, name, persisted],
  )
  const hasLinkedGlobalDefinition = linkedGlobalDefinition !== null
  const isSharedSave = hasLinkedGlobalDefinition && authoredDirty
  const canEditSharedDefinition = linkedGlobalDefinition?.is_authority === true
  const isSaving = saveMutation.isPending
  const saveDisabled = isSaving || (isSharedSave && !canEditSharedDefinition)
  const errorText = describeSharedDefinitionSaveError(saveError)

  const saveShared = () => {
    setSaveError(null)
    if (linkedGlobalDefinition && !linkedGlobalDefinition.is_authority) {
      setSaveError(new Error('Only the definition authority can edit shared authored fields.'))
      return
    }
    saveMutation.mutate()
  }

  return {
    linkedGlobalDefinition,
    hasLinkedGlobalDefinition,
    authoredDirty,
    isSharedSave,
    canEditSharedDefinition,
    isSaving,
    saveDisabled,
    errorText,
    saveShared,
  }
}