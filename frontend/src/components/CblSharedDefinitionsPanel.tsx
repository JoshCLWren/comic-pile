import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router-dom'
import { queryKeys } from '../query/queryKeys'
import { invalidateAfterGlobalCblDefinitionMutation } from '../query/globalCblCacheEffects'
import {
  globalCblApi,
  type GlobalCblDefinitionSummary,
} from '../services/api-global-cbl'
import { getApiErrorStatus } from '../utils/apiError'

function adoptionLabel(definition: GlobalCblDefinitionSummary): string {
  if (definition.my_adoption_id == null) return 'Not adopted'
  if (definition.my_unresolved_reference_count > 0) {
    return `Adopted · ${definition.my_unresolved_reference_count} unresolved`
  }
  return `Adopted · ${definition.my_resolved_entry_count} mapped`
}

function adoptionTone(definition: GlobalCblDefinitionSummary): string {
  if (definition.my_adoption_id == null) return 'text-[var(--theme-text-muted)]'
  if (definition.my_unresolved_reference_count > 0) return 'text-[var(--theme-warning)]'
  return 'text-[var(--theme-success)]'
}

function removeErrorMessage(error: unknown): string {
  const status = getApiErrorStatus(error)
  if (status === 404) return 'That adoption was not found. It may already be removed.'
  return error instanceof Error && error.message ? error.message : 'Unable to remove your adoption.'
}

function adoptErrorMessage(error: unknown): string {
  const status = getApiErrorStatus(error)
  if (status === 409) return 'This definition cannot be adopted because it would create a cycle in your reading graph.'
  if (status === 404) return 'This shared definition is no longer available.'
  return error instanceof Error && error.message ? error.message : 'Unable to adopt this shared definition.'
}

/** Discover shared CBL definitions and manage the current reader's own adoption. */
export function CblSharedDefinitionsPanel() {
  const queryClient = useQueryClient()
  const [message, setMessage] = useState<string | null>(null)
  const [busyId, setBusyId] = useState<number | null>(null)

  const definitionsQuery = useQuery({
    queryKey: queryKeys.globalCblDefinitions.list(null),
    queryFn: () => globalCblApi.list({ page_size: 50 }),
  })

  const adoptMutation = useMutation({
    mutationFn: async (definitionId: number) => { console.log('MUTATE FN', definitionId); try { const r = await globalCblApi.adopt(definitionId); console.log('ADOPT RESULT', r); return r } catch (e) { console.log('ADOPT ERROR', (e as any)?.config?.url, (e as any)?.config?.baseURL, (e as any)?.response?.status); throw e } },
    onMutate: (definitionId) => {
      setBusyId(definitionId)
      setMessage(null)
    },
    onSuccess: async (result) => {
      await invalidateAfterGlobalCblDefinitionMutation(queryClient, {
        definitionId: result.definition_id,
        participationListId: result.custom_cbl_list_id,
      })
      setMessage(
        result.already_adopted
          ? 'You have already adopted this shared definition. Your personal Reading List is unchanged.'
          : 'Shared definition adopted. Your personal Reading List was created from the shared definition.',
      )
    },
    onError: (error) => {
      setMessage(adoptErrorMessage(error))
    },
    onSettled: () => setBusyId(null),
  })

  const removeMutation = useMutation({
    mutationFn: (definition: GlobalCblDefinitionSummary) =>
      // SAFETY: my_adoption_id is present for definitions the reader has adopted.
      globalCblApi.removeAdoption(definition.id, definition.my_adoption_id as number),
    onMutate: (definition) => {
      setBusyId(definition.id)
      setMessage(null)
    },
    onSuccess: async (_void, definition) => {
      await invalidateAfterGlobalCblDefinitionMutation(queryClient, {
        definitionId: definition.id,
        participationListId: definition.my_custom_cbl_list_id,
      })
      setMessage('Your adoption was removed. The shared definition and other readers are unchanged.')
    },
    onError: (error) => {
      setMessage(removeErrorMessage(error))
    },
    onSettled: () => setBusyId(null),
  })

  const definitions = definitionsQuery.data?.definitions ?? []

  return (
    <section
      aria-label="Shared CBL definitions"
      className="surface-panel rounded-xl p-4"
      data-testid="shared-cbl-definitions-panel"
    >
      <div className="space-y-1">
        <p className="text-xs font-bold uppercase tracking-[0.18em] text-[var(--theme-text-muted)]">
          Shared definitions
        </p>
        <h2 className="text-lg font-semibold text-[var(--theme-text-primary)]">
          Discover shared Reading List definitions
        </h2>
        <p className="text-sm text-[var(--theme-text-muted)]">
          Adopt a shared definition to get your own personal Reading List. Your progress, skips, and overlap
          choices stay yours. Removing your adoption only affects you.
        </p>
      </div>

      {message && (
        <p className="mt-3 text-sm text-[var(--theme-text-primary)]" role="status" data-testid="shared-cbl-definitions-message">
          {message}
        </p>
      )}

      {definitionsQuery.isPending && (
        <p className="mt-3 text-sm text-[var(--theme-text-muted)]">Loading shared definitions…</p>
      )}
      {definitionsQuery.isError && (
        <div className="mt-3 space-y-2" role="alert">
          <p className="text-sm text-[var(--theme-danger)]">Unable to load shared definitions.</p>
          <button
            type="button"
            onClick={() => void definitionsQuery.refetch()}
            className="min-h-11 rounded-lg px-3 text-sm font-bold text-[var(--theme-primary-action)] hover:underline"
          >
            Retry
          </button>
        </div>
      )}

      {!definitionsQuery.isPending && !definitionsQuery.isError && definitions.length === 0 && (
        <p className="mt-3 text-sm text-[var(--theme-text-muted)]">No shared definitions available yet.</p>
      )}

      {definitions.length > 0 && (
        <ul className="mt-4 space-y-3">
          {definitions.map((definition) => {
            const adopted = definition.my_adoption_id != null
            const busy = busyId === definition.id
            return (
              <li
                key={definition.id}
                data-testid={`shared-cbl-definition-${definition.id}`}
                className="rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-subtle)] p-3"
              >
                <div className="flex flex-wrap items-start justify-between gap-3">
                  <div className="min-w-0 flex-1 space-y-1">
                    <p className="text-sm font-semibold text-[var(--theme-text-primary)]">{definition.name}</p>
                    {definition.description && (
                      <p className="text-sm text-[var(--theme-text-muted)]">{definition.description}</p>
                    )}
                    <p className="text-xs text-[var(--theme-text-muted)]">
                      {definition.entry_count} entries · {definition.mode} · {definition.adopter_count}{' '}
                      {definition.adopter_count === 1 ? 'reader' : 'readers'}
                    </p>
                    <p className={`text-xs font-semibold ${adoptionTone(definition)}`} data-testid={`shared-cbl-definition-${definition.id}-adoption-state`}>
                      {adoptionLabel(definition)}
                    </p>
                  </div>
                  <div className="flex flex-wrap items-center gap-2">
                    {adopted && definition.my_custom_cbl_list_id != null && (
                      <Link
                        to={`/reading-lists/${definition.my_custom_cbl_list_id}`}
                        className="min-h-11 rounded-lg px-3 py-2 text-sm font-bold text-[var(--theme-primary-action)] hover:underline"
                      >
                        Open my list
                      </Link>
                    )}
                    {adopted ? (
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => removeMutation.mutate(definition)}
                        className="min-h-11 rounded-lg border border-[var(--theme-border)] px-3 py-2 text-sm font-semibold text-[var(--theme-text-primary)] disabled:opacity-50"
                        data-testid={`shared-cbl-definition-${definition.id}-remove`}
                      >
                        {busy ? 'Removing…' : 'Remove my adoption'}
                      </button>
                    ) : (
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => { console.log('ADOPT CLICK', definition.id); adoptMutation.mutate(definition.id) }}
                        className="min-h-11 rounded-lg border border-[var(--theme-primary-action)] px-3 py-2 text-sm font-bold text-[var(--theme-primary-action)] disabled:opacity-50"
                        data-testid={`shared-cbl-definition-${definition.id}-adopt`}
                      >
                        {busy ? 'Adopting…' : 'Adopt'}
                      </button>
                    )}
                  </div>
                </div>
              </li>
            )
          })}
        </ul>
      )}
    </section>
  )
}
