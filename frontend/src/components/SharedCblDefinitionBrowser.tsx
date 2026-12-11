import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router-dom'
import { globalCblDefinitionsApi } from '../services/api-global-cbl-definitions'
import {
  invalidateAfterGlobalCblAdoptionChange,
  invalidateGlobalCblDefinitions,
} from '../query/globalCblCacheEffects'
import { queryKeys } from '../query/queryKeys'

/** One pending discover/adopt/remove action, used to drive per-row busy state. */
type DefinitionAction =
  | { kind: 'adopt'; definitionId: number }
  | { kind: 'remove'; definitionId: number; adoptionId: number }

/** One bounded discovery page; the service caps pages at 50. */
const DEFINITION_PAGE_SIZE = 20

/**
 * Shared CBL definition discovery and per-reader adoption (#6291).
 *
 * Every definition is shown with the reader's own adoption state. Adopting
 * links the reader's personal Reading List to the shared definition — the
 * definition is never cloned — and removing an adoption is scoped to this
 * reader only: the definition and every other reader's view are untouched.
 */
export default function SharedCblDefinitionBrowser() {
  const queryClient = useQueryClient()
  const [definitionAction, setDefinitionAction] = useState<DefinitionAction | null>(null)
  const [definitionMessage, setDefinitionMessage] = useState<string | null>(null)

  const globalDefsQuery = useQuery({
    queryKey: queryKeys.globalCblDefinitions.list(DEFINITION_PAGE_SIZE, null),
    queryFn: () => globalCblDefinitionsApi.list({ pageSize: DEFINITION_PAGE_SIZE }),
    staleTime: 30_000,
  })

  const adoptDefinition = useMutation({
    mutationFn: (definitionId: number) => globalCblDefinitionsApi.adopt(definitionId),
    onMutate: (definitionId) => {
      setDefinitionAction({ kind: 'adopt', definitionId })
      setDefinitionMessage(null)
    },
    onSuccess: async (result) => {
      setDefinitionMessage(
        result.already_adopted
          ? 'You already adopted this shared definition. Your personal Reading List is unchanged.'
          : 'Shared definition adopted. Your personal Reading List was created from the shared definition.',
      )
      await invalidateAfterGlobalCblAdoptionChange(queryClient, result.custom_cbl_list_id)
    },
    onError: (error: unknown) => {
      setDefinitionMessage(error instanceof Error ? error.message : 'Unable to adopt this shared definition.')
    },
    onSettled: () => setDefinitionAction(null),
  })

  const removeDefinitionAdoption = useMutation({
    mutationFn: ({ definitionId, adoptionId }: { definitionId: number; adoptionId: number }) =>
      globalCblDefinitionsApi.removeAdoption(definitionId, adoptionId),
    onMutate: ({ definitionId, adoptionId }) => {
      setDefinitionAction({ kind: 'remove', definitionId, adoptionId })
      setDefinitionMessage(null)
    },
    onSuccess: async () => {
      setDefinitionMessage('Adoption removed for you. The shared definition and other readers were not changed.')
      await Promise.all([
        invalidateGlobalCblDefinitions(queryClient),
        queryClient.invalidateQueries({ queryKey: queryKeys.customCBLs.all }),
      ])
    },
    onError: (error: unknown) => {
      setDefinitionMessage(error instanceof Error ? error.message : 'Unable to remove this adoption.')
    },
    onSettled: () => setDefinitionAction(null),
  })

  return (
    <section aria-labelledby="shared-definitions-heading" className="space-y-3 rounded-2xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-4">
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div>
          <h2 id="shared-definitions-heading" className="text-base font-black text-[var(--theme-text-primary)]">
            Shared CBL definitions
          </h2>
          <p className="mt-1 text-sm text-[var(--theme-text-muted)]">
            Adopt a shared definition to get its authored reading order as your own Reading List. Your progress, skips, and overlap choices stay personal.
          </p>
        </div>
      </div>
      {definitionMessage && (
        <p role="status" className="text-sm text-[var(--theme-text-primary)]">{definitionMessage}</p>
      )}
      {globalDefsQuery.isPending && (
        <p role="status" className="text-sm text-[var(--theme-text-muted)]">Loading shared definitions…</p>
      )}
      {globalDefsQuery.isError && (
        <div role="alert" className="space-y-2 text-sm text-[var(--theme-error)]">
          <p>Unable to load shared CBL definitions.</p>
          <button type="button" onClick={() => void globalDefsQuery.refetch()} className="min-h-9 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)]">Try again</button>
        </div>
      )}
      {globalDefsQuery.data && globalDefsQuery.data.definitions.length === 0 && (
        <p className="text-sm text-[var(--theme-text-muted)]">No shared CBL definitions are available yet.</p>
      )}
      {globalDefsQuery.data && globalDefsQuery.data.definitions.length > 0 && (
        <ul className="grid gap-2" aria-label="Shared CBL definitions">
          {globalDefsQuery.data.definitions.map((definition) => {
            const adopted = definition.my_adoption_id !== null && definition.my_custom_cbl_list_id !== null
            const busy = definitionAction?.definitionId === definition.id && (adoptDefinition.isPending || removeDefinitionAdoption.isPending)
            return (
              <li key={definition.id} className="rounded-xl border border-[var(--theme-border)] p-3" data-testid={`global-cbl-definition-${definition.id}`}>
                <div className="flex flex-wrap items-start justify-between gap-3">
                  <div className="min-w-0 flex-1 space-y-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="text-sm font-bold text-[var(--theme-text-primary)]">{definition.name}</span>
                      <span className="rounded-full border border-[var(--theme-border)] px-2 py-0.5 text-[11px] font-bold text-[var(--theme-text-muted)]">
                        {definition.mode === 'strict' ? 'Strict order' : 'Loose order'}
                      </span>
                      {adopted && (
                        <span className="rounded-full border border-[var(--theme-success)] px-2 py-0.5 text-[11px] font-bold text-[var(--theme-success)]" data-testid={`global-cbl-adopted-${definition.id}`}>
                          Adopted
                        </span>
                      )}
                    </div>
                    {definition.description && (
                      <p className="text-xs text-[var(--theme-text-muted)]">{definition.description}</p>
                    )}
                    <p className="text-xs text-[var(--theme-text-dim)]">
                      {definition.entry_count} entries · {definition.adopter_count} {definition.adopter_count === 1 ? 'adopter' : 'adopters'}
                      {adopted && definition.my_unresolved_reference_count > 0
                        ? ` · ${definition.my_unresolved_reference_count} unresolved for you`
                        : ''}
                    </p>
                  </div>
                  <div className="flex flex-wrap items-center gap-2">
                    {adopted && definition.my_custom_cbl_list_id !== null && (
                      <Link to={`/reading-lists/${definition.my_custom_cbl_list_id}`} className="min-h-9 inline-flex items-center rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)]">
                        Open my list
                      </Link>
                    )}
                    {adopted && definition.my_adoption_id !== null ? (
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => removeDefinitionAdoption.mutate({ definitionId: definition.id, adoptionId: definition.my_adoption_id ?? 0 })}
                        className="min-h-9 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-muted)] hover:bg-[var(--theme-bg-hover)] disabled:opacity-50"
                      >
                        {busy ? 'Removing…' : 'Remove adoption'}
                      </button>
                    ) : (
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => adoptDefinition.mutate(definition.id)}
                        className="min-h-9 rounded-lg bg-[var(--theme-continuity-accent)] px-3 text-xs font-black text-[var(--theme-primary-action-text)] disabled:opacity-50"
                      >
                        {busy ? 'Adopting…' : 'Adopt'}
                      </button>
                    )}
                  </div>
                </div>
                <details className="mt-2">
                  <summary className="cursor-pointer text-xs font-bold text-[var(--theme-text-muted)]">Definition details</summary>
                  <div className="mt-2 space-y-1 text-xs text-[var(--theme-text-dim)]">
                    <p>Definition revision {definition.revision.slice(0, 19)}</p>
                    <p>Shared authored fields: name, description, order, checkpoints, gates.</p>
                    <p>Personal fields: skipped entries, overlap choices, read progress, ratings, queue position.</p>
                  </div>
                </details>
              </li>
            )
          })}
        </ul>
      )}
    </section>
  )
}