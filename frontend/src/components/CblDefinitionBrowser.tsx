import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import { Link, useNavigate } from 'react-router-dom'
import {
  applyAdoptedGlobalCblDefinition,
  applyRemovedGlobalCblAdoption,
  invalidateGlobalCblDefinitions,
} from '../query/globalCblCacheEffects'
import { queryKeys } from '../query/queryKeys'
import {
  globalCblDefinitionsApi,
  type GlobalCblDefinitionSummary,
} from '../services/api-global-cbl-definitions'
import ConfirmDialog from './ConfirmDialog'

/** The v2 list endpoint caps pages at 50 (#6288). */
const PAGE_SIZE = 50

/** One authored entry row in the shared-definition detail readout. */
function gateLabel(gate: string): string {
  if (gate === 'hold') return 'Hold until reached'
  if (gate === 'after_previous') return 'Wait for previous entry'
  return 'No extra wait'
}

/**
 * Shared CBL definition discovery (#6291).
 *
 * Every row presents one shared definition together with the caller's own
 * adoption state. Adopting uses the shared definition without cloning it;
 * removing an adoption is scoped to the current reader only — the definition
 * and every other reader's participation stay untouched.
 */
export default function CblDefinitionBrowser() {
  const queryClient = useQueryClient()
  const navigate = useNavigate()
  const [pageToken, setPageToken] = useState<string | null>(null)
  const [expandedId, setExpandedId] = useState<number | null>(null)
  const [removalTarget, setRemovalTarget] = useState<GlobalCblDefinitionSummary | null>(null)

  const listQuery = useQuery({
    queryKey: queryKeys.globalCblDefinitions.list(pageToken, PAGE_SIZE),
    queryFn: () => globalCblDefinitionsApi.list({ pageSize: PAGE_SIZE, pageToken }),
    placeholderData: keepPreviousData,
  })

  const detailQuery = useQuery({
    queryKey: expandedId !== null
      ? queryKeys.globalCblDefinitions.detail(expandedId)
      : queryKeys.globalCblDefinitions.detail(0),
    queryFn: () => {
      if (expandedId === null) throw new Error('Choose a shared definition first.')
      return globalCblDefinitionsApi.detail(expandedId)
    },
    enabled: expandedId !== null,
  })

  const adoptMutation = useMutation({
    mutationFn: (definitionId: number) => globalCblDefinitionsApi.adopt(definitionId),
    onSuccess: async (adoption) => {
      await applyAdoptedGlobalCblDefinition(queryClient, adoption)
      // An adoption is personal progress: open the caller's own participation
      // list, never a clone of the definition.
      navigate(`/reading-lists/${adoption.custom_cbl_list_id}`)
    },
  })

  const removeMutation = useMutation({
    mutationFn: (summary: GlobalCblDefinitionSummary) =>
      globalCblDefinitionsApi.removeAdoption(summary.id, summary.my_adoption_id ?? 0),
    onSuccess: async (_void, summary) => {
      if (summary.my_custom_cbl_list_id != null) {
        await applyRemovedGlobalCblAdoption(queryClient, summary.id, summary.my_custom_cbl_list_id)
      } else {
        await invalidateGlobalCblDefinitions(queryClient)
      }
      setRemovalTarget(null)
    },
    onError: () => setRemovalTarget(null),
  })

  const definitions = listQuery.data?.definitions ?? []
  const nextPageToken = listQuery.data?.next_page_token ?? null
  const adoptError = adoptMutation.error
    ? adoptMutation.error instanceof Error
      ? adoptMutation.error.message
      : 'Unable to adopt this shared definition.'
    : null
  const removeError = removeMutation.error
    ? removeMutation.error instanceof Error
      ? removeMutation.error.message
      : 'Unable to remove your adoption.'
    : null
  const detail = expandedId !== null && detailQuery.data?.id === expandedId ? detailQuery.data : null

  return (
    <section
      className="space-y-3 rounded-2xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-4"
      aria-labelledby="shared-definitions-heading"
      data-testid="shared-cbl-definitions"
    >
      <div>
        <h2 id="shared-definitions-heading" className="text-base font-black text-[var(--theme-text-primary)]">
          Shared reading lists
        </h2>
        <p className="mt-1 text-xs text-[var(--theme-text-muted)]">
          One shared definition per reading order. Adopting adds it to your own Reading Lists without
          cloning it; removing your adoption never affects the definition or other readers.
        </p>
      </div>

      {listQuery.isPending && (
        <p role="status" className="text-sm text-[var(--theme-text-muted)]">
          Loading shared reading lists…
        </p>
      )}
      {listQuery.isError && (
        <div role="alert" className="space-y-2 text-sm text-[var(--theme-error)]">
          <p>Unable to load shared reading lists.</p>
          <button
            type="button"
            onClick={() => void listQuery.refetch()}
            className="min-h-9 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)]"
          >
            Try again
          </button>
        </div>
      )}

      {definitions.length === 0 && listQuery.isSuccess && (
        <p className="text-sm text-[var(--theme-text-muted)]">
          No shared reading lists are available yet. CBL sources below can still be adopted into your
          own Reading List.
        </p>
      )}

      {definitions.length > 0 && (
        <ul className="space-y-2" aria-label="Shared reading list definitions">
          {definitions.map((definition) => {
            const adopted = definition.my_adoption_id != null
            return (
              <li
                key={definition.id}
                className="rounded-xl border border-[var(--theme-border)] p-3"
                data-testid={`shared-definition-${definition.id}`}
              >
                <div className="flex flex-wrap items-center gap-2">
                  <button
                    type="button"
                    onClick={() => setExpandedId(expandedId === definition.id ? null : definition.id)}
                    aria-expanded={expandedId === definition.id}
                    className="min-w-0 flex-1 text-left text-sm font-bold text-[var(--theme-text-primary)] hover:underline"
                  >
                    {definition.name}
                  </button>
                  <span className="rounded-full border border-[var(--theme-border)] px-2 py-0.5 text-[11px] font-bold text-[var(--theme-text-muted)]">
                    {definition.mode === 'strict' ? 'Strict' : 'Loose'}
                  </span>
                  {definition.is_authority && (
                    <span className="rounded-full border border-[var(--theme-comic-accent)] px-2 py-0.5 text-[11px] font-bold text-[var(--theme-comic-accent)]">
                      You author this
                    </span>
                  )}
                  {adopted ? (
                    <span
                      className="rounded-full border border-[var(--theme-success)] px-2 py-0.5 text-[11px] font-bold text-[var(--theme-success)]"
                      data-testid={`shared-definition-adopted-${definition.id}`}
                    >
                      Adopted by you
                    </span>
                  ) : (
                    <span className="rounded-full border border-[var(--theme-border)] px-2 py-0.5 text-[11px] font-bold text-[var(--theme-text-dim)]">
                      Not adopted
                    </span>
                  )}
                </div>
                <p className="mt-1 text-xs text-[var(--theme-text-dim)]">
                  {definition.entry_count} {definition.entry_count === 1 ? 'entry' : 'entries'} ·{' '}
                  {definition.adopter_count} {definition.adopter_count === 1 ? 'adopter' : 'adopters'}
                  {definition.my_unresolved_reference_count > 0
                    ? ` · ${definition.my_unresolved_reference_count} unresolved for you`
                    : ''}
                </p>
                <div className="mt-2 flex flex-wrap gap-2">
                  {adopted ? (
                    <>
                      {definition.my_custom_cbl_list_id != null && (
                        <Link
                          to={`/reading-lists/${definition.my_custom_cbl_list_id}`}
                          className="inline-flex min-h-9 items-center rounded-lg border border-[var(--theme-continuity-accent)] px-3 text-xs font-bold text-[var(--theme-continuity-accent)] hover:bg-[var(--theme-bg-hover)]"
                        >
                          Open my Reading List #{definition.my_custom_cbl_list_id}
                        </Link>
                      )}
                      <button
                        type="button"
                        disabled={removeMutation.isPending}
                        onClick={() => setRemovalTarget(definition)}
                        className="min-h-9 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-muted)] hover:bg-[var(--theme-bg-hover)] disabled:opacity-50"
                      >
                        Remove my adoption
                      </button>
                    </>
                  ) : (
                    <button
                      type="button"
                      disabled={adoptMutation.isPending}
                      onClick={() => adoptMutation.mutate(definition.id)}
                      className="min-h-9 rounded-lg bg-[var(--theme-continuity-accent)] px-3 text-xs font-black text-[var(--theme-primary-action-text)] disabled:opacity-50"
                    >
                      {adoptMutation.isPending ? 'Adopting…' : 'Adopt'}
                    </button>
                  )}
                </div>

                {expandedId === definition.id && (
                  <div className="mt-3 space-y-2 border-t border-[var(--theme-border)] pt-3" data-testid={`shared-definition-detail-${definition.id}`}>
                    {detailQuery.isPending && (
                      <p role="status" className="text-xs text-[var(--theme-text-muted)]">
                        Loading the shared definition…
                      </p>
                    )}
                    {detailQuery.isError && (
                      <p role="alert" className="text-xs text-[var(--theme-error)]">
                        Unable to load this shared definition.
                      </p>
                    )}
                    {detail && (
                      <>
                        {detail.description && (
                          <p className="text-xs text-[var(--theme-text-muted)]">{detail.description}</p>
                        )}
                        <p className="text-xs text-[var(--theme-text-dim)]">
                          Revision {detail.revision.slice(0, 8)} · authored order, checkpoints and gates
                          are shared; your skips, overlap choices and reading history stay personal.
                        </p>
                        {detail.entries.length > 0 && (
                          <ol className="max-h-56 space-y-1 overflow-y-auto pr-1" aria-label="Authored entries">
                            {detail.entries.map((entry) => (
                              <li
                                key={entry.id}
                                className="flex flex-wrap items-center gap-2 rounded-lg border border-[var(--theme-border)] px-2 py-1 text-xs text-[var(--theme-text-primary)]"
                              >
                                <span className="text-[11px] font-bold text-[var(--theme-text-dim)]">{entry.position + 1}</span>
                                <span className="min-w-0 flex-1 truncate">
                                  {entry.issue_id != null
                                    ? `Issue #${entry.issue_id}`
                                    : entry.external_issue_identity_id != null
                                      ? `External identity #${entry.external_issue_identity_id}`
                                      : 'Unresolved reference'}
                                </span>
                                {entry.is_checkpoint && (
                                  <span className="rounded-full border border-[var(--theme-comic-accent)] px-2 py-0.5 text-[10px] font-bold text-[var(--theme-comic-accent)]">
                                    Checkpoint
                                  </span>
                                )}
                                <span className="text-[var(--theme-text-muted)]">{gateLabel(entry.gate)}</span>
                              </li>
                            ))}
                          </ol>
                        )}
                        {detail.my_unresolved_references.length > 0 && (
                          <p className="text-xs text-[var(--theme-warning)]" role="status">
                            {detail.my_unresolved_references.length}{' '}
                            {detail.my_unresolved_references.length === 1 ? 'entry could' : 'entries could'} not be
                            mapped to your issues yet.
                          </p>
                        )}
                      </>
                    )}
                  </div>
                )}
              </li>
            )
          })}
        </ul>
      )}

      {nextPageToken !== null && (
        <button
          type="button"
          onClick={() => setPageToken(nextPageToken)}
          className="min-h-9 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)]"
        >
          Next page
        </button>
      )}

      {adoptError && (
        <p role="alert" className="text-sm text-[var(--theme-error)]">
          {adoptError}
        </p>
      )}
      {removeError && (
        <p role="alert" className="text-sm text-[var(--theme-error)]">
          {removeError}
        </p>
      )}

      <ConfirmDialog
        isOpen={removalTarget !== null}
        title="Remove your adoption?"
        isPending={removeMutation.isPending}
        error={removeMutation.error ? removeError : null}
        confirmLabel="Remove my adoption"
        pendingLabel="Removing…"
        onConfirm={() => {
          if (removalTarget) removeMutation.mutate(removalTarget)
        }}
        onCancel={() => setRemovalTarget(null)}
        testId="remove-adoption-dialog"
      >
        {removalTarget && (
          <>
            <p className="text-sm text-[var(--theme-text-muted)]">
              This removes only your adoption of{' '}
              <span className="font-bold text-[var(--theme-text-primary)]">{removalTarget.name}</span> and
              your personal Reading List copy. The shared definition and every other reader&apos;s
              adoption are not changed.
            </p>
            <p className="mt-2 text-xs text-[var(--theme-text-dim)]">
              Your reading history, ratings and queue are not changed.
            </p>
          </>
        )}
      </ConfirmDialog>
    </section>
  )
}
