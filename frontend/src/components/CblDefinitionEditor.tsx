import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useEffect, useMemo, useState } from 'react'
import { applyGlobalCblDefinitionEdit } from '../query/globalCblCacheEffects'
import { queryKeys } from '../query/queryKeys'
import {
  globalCblDefinitionsApi,
  type GlobalCblDefinitionDetail,
  type GlobalCblDefinitionWrite,
} from '../services/api-global-cbl-definitions'
import {
  describeGlobalCblDefinitionEditError,
  type GlobalCblDefinitionErrorDetail,
  decodeGlobalCblDefinitionError,
} from '../utils/readingListAuthoring'

interface CblDefinitionEditorProps {
  definitionId: number
}

interface EntryDraft {
  key: string
  issueId: string
  externalIssueIdentityId: number | null
  gate: 'none' | 'after_previous' | 'hold'
  isCheckpoint: boolean
}

function toEntryDraft(entry: GlobalCblDefinitionDetail['entries'][number]): EntryDraft {
  return {
    key: `entry-${entry.id}`,
    issueId: entry.issue_id != null ? String(entry.issue_id) : '',
    externalIssueIdentityId: entry.external_issue_identity_id ?? null,
    gate: entry.gate === 'hold' || entry.gate === 'after_previous' ? entry.gate : 'none',
    isCheckpoint: entry.is_checkpoint,
  }
}

function sameDrafts(a: readonly EntryDraft[], b: readonly EntryDraft[]): boolean {
  if (a.length !== b.length) return false
  return a.every((draft, index) => {
    const other = b[index]
    return (
      draft.issueId === other.issueId &&
      draft.externalIssueIdentityId === other.externalIssueIdentityId &&
      draft.gate === other.gate &&
      draft.isCheckpoint === other.isCheckpoint
    )
  })
}

/**
 * Trusted authored editor for one shared CBL definition (#6291).
 *
 * Only the definition authority may edit (the server answers 403 otherwise),
 * and every write is fenced by `expected_revision` taken from the revision
 * last read: a stale fence is answered 409 with
 * `global_cbl_definition_revision_conflict`, which surfaces here with a
 * reload path. A successful edit refreshes every adopter's authored view
 * while each reader's personal state (skips, overlap choices, reading
 * history) is preserved by the cache effects.
 */
export default function CblDefinitionEditor({ definitionId }: CblDefinitionEditorProps) {
  const queryClient = useQueryClient()
  const detailQuery = useQuery({
    queryKey: queryKeys.globalCblDefinitions.detail(definitionId),
    queryFn: () => globalCblDefinitionsApi.detail(definitionId),
  })

  const [loadedDefinitionId, setLoadedDefinitionId] = useState<number | null>(null)
  // Bumped when the reader explicitly reloads after a revision conflict so the
  // draft reseeds from the next fetched detail even though the id is unchanged.
  const [seedRequested, setSeedRequested] = useState(false)
  const [revision, setRevision] = useState('')
  const [name, setName] = useState('')
  const [description, setDescription] = useState('')
  const [mode, setMode] = useState('strict')
  const [entries, setEntries] = useState<EntryDraft[]>([])
  const [editError, setEditError] = useState<GlobalCblDefinitionErrorDetail | null>(null)
  const [status, setStatus] = useState<string | null>(null)

  // Seed the draft only when a different definition is opened or a conflict
  // reload requested a reseed, keyed on the fetched detail's identity so a
  // background refetch can update the cache without clobbering an in-progress
  // edit. A reload click arms `seedRequested`, but the click's synchronous
  // effect pass can still see the pre-refetch cached detail; the request is
  // only cleared once the seed actually consumed the newer revision, so the
  // request survives until the refetched detail renders.
  const detail = detailQuery.data
  const detailFetchedAt = detailQuery.dataUpdatedAt
  useEffect(() => {
    if (!detail) return
    const reseedPending = seedRequested && detail.revision !== revision
    if (detail.id === loadedDefinitionId && !reseedPending) return
    setLoadedDefinitionId(detail.id)
    setRevision(detail.revision)
    setName(detail.name)
    setDescription(detail.description ?? '')
    setMode(detail.mode)
    setEntries(detail.entries.map(toEntryDraft))
    setEditError(null)
    setStatus(null)
    setSeedRequested(false)
  }, [detail, detailFetchedAt, loadedDefinitionId, revision, seedRequested])

  const persisted = detail && detail.id === loadedDefinitionId ? detail : null
  const dirty = useMemo(() => {
    if (!persisted) return false
    return (
      name.trim() !== persisted.name ||
      (description.trim() || '') !== (persisted.description ?? '') ||
      mode !== persisted.mode ||
      !sameDrafts(entries, persisted.entries.map(toEntryDraft))
    )
  }, [description, entries, mode, name, persisted])

  const saveMutation = useMutation({
    mutationFn: (body: GlobalCblDefinitionWrite) => globalCblDefinitionsApi.edit(definitionId, body),
    onSuccess: async (result) => {
      await applyGlobalCblDefinitionEdit(queryClient, result)
      setRevision(result.definition.revision)
      setLoadedDefinitionId(result.definition.id)
      setEditError(null)
      setStatus(
        `Shared definition saved and applied to ${result.propagated_adoption_count} ${
          result.propagated_adoption_count === 1 ? 'adoption' : 'adoptions'
        }. Personal skips and reading history were not changed.`,
      )
    },
    onError: (error) => {
      setStatus(null)
      setEditError(decodeGlobalCblDefinitionError(error))
    },
  })

  if (detailQuery.isPending) {
    return (
      <p role="status" className="text-sm text-[var(--theme-text-muted)]">
        Loading the shared definition…
      </p>
    )
  }
  if (detailQuery.isError || !detail) {
    return (
      <p role="alert" className="text-sm text-[var(--theme-error)]">
        Unable to load this shared definition.
      </p>
    )
  }
  if (!detail.is_authority) {
    return (
      <p role="alert" className="text-sm text-[var(--theme-text-muted)]" data-testid="definition-not-authority">
        Only this shared definition&apos;s authority can edit it. Your own Reading List and progress
        stay personal.
      </p>
    )
  }

  const buildBody = (): GlobalCblDefinitionWrite => ({
    expected_revision: revision,
    name: name.trim(),
    description: description.trim() ? description.trim() : null,
    mode,
    entries: entries
      .filter((entry) => entry.issueId.trim() !== '' || entry.externalIssueIdentityId != null)
      .map((entry) => {
        const parsedIssueId = Number.parseInt(entry.issueId, 10)
        return {
          issue_id: Number.isInteger(parsedIssueId) && parsedIssueId > 0 ? parsedIssueId : null,
          external_issue_identity_id: entry.externalIssueIdentityId,
          gate: entry.gate,
          is_checkpoint: entry.isCheckpoint,
          checkpoint_target_issue_ids: [],
        }
      }),
  })

  const onSave = () => {
    if (!dirty || saveMutation.isPending) return
    saveMutation.mutate(buildBody())
  }

  const errorMessage = editError
    ? describeGlobalCblDefinitionEditError(editError, 'Unable to save this shared definition.')
    : null

  return (
    <form
      className="space-y-3"
      data-testid="shared-definition-editor"
      onSubmit={(event) => {
        event.preventDefault()
        onSave()
      }}
    >
      <p className="text-xs text-[var(--theme-text-dim)]">
        Authored fields (name, mode, order, checkpoints, gates) are shared with every adopter. Saving is
        fenced at revision {revision.slice(0, 8)}.
      </p>
      <label className="block text-sm font-bold text-[var(--theme-text-primary)]">
        Name
        <input
          type="text"
          value={name}
          onChange={(event) => setName(event.target.value)}
          className="mt-1 w-full rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-page)] px-3 py-2 text-sm text-[var(--theme-text-primary)]"
          aria-label="Shared definition name"
        />
      </label>
      <label className="block text-sm font-bold text-[var(--theme-text-primary)]">
        Description
        <textarea
          value={description}
          onChange={(event) => setDescription(event.target.value)}
          rows={2}
          className="mt-1 w-full rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-page)] px-3 py-2 text-sm text-[var(--theme-text-primary)]"
          aria-label="Shared definition description"
        />
      </label>
      <fieldset className="space-y-2">
        <legend className="text-sm font-bold text-[var(--theme-text-primary)]">Mode</legend>
        <label className="flex items-start gap-2 text-sm text-[var(--theme-text-primary)]">
          <input
            type="radio"
            name={`shared-definition-mode-${definitionId}`}
            value="strict"
            checked={mode === 'strict'}
            onChange={() => setMode('strict')}
            className="mt-1 h-4 w-4"
          />
          <span>
            <span className="font-bold">Strict</span>
            <span className="block text-xs text-[var(--theme-text-muted)]">
              Every unread entry waits for all earlier entries.
            </span>
          </span>
        </label>
        <label className="flex items-start gap-2 text-sm text-[var(--theme-text-primary)]">
          <input
            type="radio"
            name={`shared-definition-mode-${definitionId}`}
            value="loose"
            checked={mode === 'loose'}
            onChange={() => setMode('loose')}
            className="mt-1 h-4 w-4"
          />
          <span>
            <span className="font-bold">Loose</span>
            <span className="block text-xs text-[var(--theme-text-muted)]">
              Entries stand alone unless you add a wait.
            </span>
          </span>
        </label>
      </fieldset>

      <ol className="max-h-72 space-y-2 overflow-y-auto pr-1" aria-label="Authored entries editor">
        {entries.map((entry, index) => (
          <li
            key={entry.key}
            className="flex flex-wrap items-center gap-2 rounded-lg border border-[var(--theme-border)] px-2 py-2"
          >
            <span className="w-6 text-right text-[11px] font-bold text-[var(--theme-text-dim)]">{index + 1}</span>
            <label className="min-w-0 flex-1 text-xs font-bold text-[var(--theme-text-muted)]">
              Issue ID
              <input
                type="number"
                value={entry.issueId}
                onChange={(event) =>
                  setEntries((current) =>
                    current.map((item, itemIndex) =>
                      itemIndex === index ? { ...item, issueId: event.target.value } : item,
                    ),
                  )
                }
                className="mt-1 w-full rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-page)] px-2 py-1 text-sm text-[var(--theme-text-primary)]"
                aria-label={`Entry ${index + 1} issue ID`}
              />
            </label>
            <label className="text-xs font-bold text-[var(--theme-text-muted)]">
              Wait
              <select
                value={entry.gate}
                onChange={(event) =>
                  setEntries((current) =>
                    current.map((item, itemIndex) =>
                      itemIndex === index
                        ? {
                            ...item,
                            // SAFETY: select options are the only EntryDraft['gate'] literals.
                            gate: event.target.value as EntryDraft['gate'],
                          }
                        : item,
                    ),
                  )
                }
                className="mt-1 ml-2 rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-page)] px-2 py-1 text-sm text-[var(--theme-text-primary)]"
                aria-label={`Entry ${index + 1} wait`}
              >
                <option value="none">No extra wait</option>
                <option value="after_previous">Wait for previous entry</option>
                <option value="hold">Hold until reached</option>
              </select>
            </label>
            <label className="flex items-center gap-1 text-xs font-bold text-[var(--theme-text-muted)]">
              <input
                type="checkbox"
                checked={entry.isCheckpoint}
                onChange={(event) =>
                  setEntries((current) =>
                    current.map((item, itemIndex) =>
                      itemIndex === index ? { ...item, isCheckpoint: event.target.checked } : item,
                    ),
                  )
                }
                aria-label={`Entry ${index + 1} crossover checkpoint`}
              />
              Checkpoint
            </label>
            <button
              type="button"
              onClick={() => setEntries((current) => current.filter((_, itemIndex) => itemIndex !== index))}
              className="min-h-9 rounded-lg border border-[var(--theme-border)] px-2 text-xs font-bold text-[var(--theme-text-muted)] hover:bg-[var(--theme-bg-hover)]"
            >
              Remove entry
            </button>
          </li>
        ))}
      </ol>
      <button
        type="button"
        onClick={() =>
          setEntries((current) => [
            ...current,
            {
              key: `new-${current.length}-${Date.now()}`,
              issueId: '',
              externalIssueIdentityId: null,
              gate: 'none',
              isCheckpoint: false,
            },
          ])
        }
        className="min-h-9 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)]"
      >
        Add entry
      </button>

      <div className="flex flex-wrap items-center gap-2">
        <button
          type="submit"
          disabled={!dirty || saveMutation.isPending}
          className="min-h-9 rounded-lg bg-[var(--theme-continuity-accent)] px-4 text-xs font-black text-[var(--theme-primary-action-text)] disabled:opacity-50"
        >
          {saveMutation.isPending ? 'Saving…' : 'Save shared definition'}
        </button>
        {editError?.code === 'global_cbl_definition_revision_conflict' && (
          <button
            type="button"
            onClick={() => {
              setEditError(null)
              setStatus(null)
              // Request a reseed of the draft from the refetched revision even
              // though the definition id is unchanged.
              setSeedRequested(true)
              void detailQuery.refetch()
            }}
            className="min-h-9 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)]"
          >
            Reload latest definition
          </button>
        )}
      </div>

      {errorMessage && (
        <p role="alert" className="text-sm text-[var(--theme-error)]" data-testid="shared-definition-edit-error">
          {errorMessage}
        </p>
      )}
      {status && (
        <p role="status" className="text-sm text-[var(--theme-success)]">
          {status}
        </p>
      )}
    </form>
  )
}
