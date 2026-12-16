import { useId, useMemo, useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import {
  customCBLApi,
  type CustomCBL,
  type ReadingListPredecessorChange,
} from '../services/api-custom-cbl'
import { applyUpdatedCustomCBL } from '../query/cacheEffects'
import { indexIssueCards, useIssueCards } from '../hooks/useIssueCards'
import {
  computeEntryRequirements,
  decodeCustomCBLError,
  describeCyclePath,
  describePredecessorChange,
} from '../utils/readingListAuthoring'
import {
  findAuthoredOrderConflicts,
  proposeAuthoredOrderCorrection,
} from '../utils/authoredOrder'
import {
  buildWritePayload,
  computeSemanticPreview,
  messageFor,
  normalizePositions,
} from './customCBLBuilderHelpers'
import CustomCBLChangePreview from './CustomCBLChangePreview'
import Modal from './Modal'

interface Props {
  /** Saved Reading List whose authored order is authoritative. */
  list: CustomCBL | null | undefined
  /** Disable applying a correction while another edit is unsaved or in flight. */
  disabled?: boolean
  /** Adopt the committed list after an explicit correction save. */
  onCorrected?: (saved: CustomCBL) => void
}

/**
 * Offer the reviewed, reversible correction promised on the Reading List reader
 * (#6157). Conflicts come from the saved list only, the proposal is computed
 * locally, and nothing is written until the reader confirms the existing
 * pending-change preview. A rejected cycle leaves the saved list untouched.
 */
export function ReadingListOrderCorrection({ list, disabled = false, onCorrected }: Props) {
  const headingId = useId()
  const queryClient = useQueryClient()
  const [reviewing, setReviewing] = useState(false)
  const [keeping, setKeeping] = useState(false)
  // The list projection carries the authored number only. The reader refines
  // conflicts with confirmed provider numbers from issue cards, so the editor
  // must load the same bounded batch to report the same conflicts (#6157).
  const entries = useMemo(() => list?.entries ?? [], [list?.entries])
  const issueCards = useIssueCards(
    entries.map((entry) => entry.issue_id),
    { enabled: entries.length > 0 },
  )
  const cardsByIssue = useMemo(() => indexIssueCards(issueCards.data), [issueCards.data])
  const numberedEntries = useMemo(
    () =>
      entries.map((entry) => ({
        ...entry,
        provider_issue_number:
          cardsByIssue.get(entry.issue_id)?.provider_issue_number ??
          entry.provider_issue_number,
        issue_number_alias:
          cardsByIssue.get(entry.issue_id)?.issue_number_alias ?? entry.issue_number_alias,
      })),
    [entries, cardsByIssue],
  )
  const conflicts = useMemo(
    () => findAuthoredOrderConflicts(numberedEntries),
    [numberedEntries],
  )
  const proposal = useMemo(
    () => proposeAuthoredOrderCorrection(numberedEntries),
    [numberedEntries],
  )
  const preview = useMemo(() => {
    if (!list || !proposal || !reviewing) return null
    const mode = list.mode ?? 'strict'
    return computeSemanticPreview(
      proposal,
      list,
      true,
      computeEntryRequirements(mode, proposal),
      computeEntryRequirements(mode, list.entries),
    )
  }, [list, proposal, reviewing])
  const mutation = useMutation({
    mutationFn: ({ confirmed }: { confirmed: ReadingListPredecessorChange[] | null }) => {
      if (!list || !proposal) throw new Error('Choose a Reading List first.')
      return customCBLApi.update(
        list.id,
        buildWritePayload(
          list.name,
          list.description ?? '',
          list.mode ?? 'strict',
          normalizePositions(proposal),
          confirmed,
          null,
          list.updated_at,
        ),
      )
    },
    onSuccess: async (saved) => {
      await applyUpdatedCustomCBL(queryClient, saved)
      setReviewing(false)
      setKeeping(false)
      onCorrected?.(saved)
    },
  })
  const errorDetail = mutation.error ? decodeCustomCBLError(mutation.error) : null
  const confirmationChanges =
    errorDetail?.code === 'reading_list_predecessor_confirmation_required' &&
    errorDetail.predecessorChanges.length > 0
      ? errorDetail.predecessorChanges
      : null
  const cycleError = errorDetail?.code === 'reading_list_cycle'
    ? describeCyclePath(errorDetail.cyclePath, (issueId) => {
        const entry = list?.entries.find((candidate) => candidate.issue_id === issueId)
        return entry ? `${entry.series_name} #${entry.issue_number}` : `Issue #${issueId}`
      })
    : null
  const staleError = errorDetail?.code === 'reading_list_stale_write'
    ? errorDetail.message ?? 'This Reading List changed since you loaded it. Refresh the list and try again.'
    : null
  const genericError = mutation.error && !cycleError && !staleError && !confirmationChanges
    ? messageFor(mutation.error, 'Unable to save the corrected order.')
    : null

  if (!list || conflicts.length === 0) return null

  const keepAuthoredOrder = () => {
    mutation.reset()
    setReviewing(false)
    setKeeping(true)
  }

  return (
    <section
      aria-labelledby={headingId}
      data-testid="reading-list-order-correction"
      className="rounded-xl border border-[var(--theme-warning)]/50 bg-[var(--theme-warning)]/10 p-3"
    >
      <h4 id={headingId} className="text-sm font-bold text-[var(--theme-warning)]">
        Order differs from publication numbering
      </h4>
      <ul className="mt-2 space-y-1" aria-label="Numbering conflicts">
        {conflicts.slice(0, 4).map((conflict) => (
          <li
            key={`${conflict.earlier.issue_id}-${conflict.later.issue_id}`}
            className="text-sm text-[var(--theme-text-primary)]"
          >
            <span className="font-semibold">{conflict.earlier.series_name ?? 'This series'}</span>{' '}
            {conflict.message}
          </li>
        ))}
        {conflicts.length > 4 && (
          <li className="text-xs text-[var(--theme-text-muted)]">
            +{conflicts.length - 4} more numbering differences in this list.
          </li>
        )}
      </ul>
      <p className="mt-2 text-xs text-[var(--theme-text-muted)]">
        Your authored order stays authoritative. Nothing changes until you review and confirm a
        correction.
      </p>
      {disabled && (
        <p className="mt-2 text-xs text-[var(--theme-text-muted)]">
          Finish the current edit before applying a correction.
        </p>
      )}

      {reviewing && preview && (
        <div className="mt-3">
          <CustomCBLChangePreview preview={preview} />
        </div>
      )}
      {reviewing && cycleError && (
        <p
          role="alert"
          data-testid="order-correction-cycle-error"
          className="mt-2 text-sm text-[var(--theme-warning)]"
        >
          {cycleError} Nothing was saved.
        </p>
      )}
      {reviewing && staleError && (
        <p role="alert" className="mt-2 text-sm text-[var(--theme-warning)]">{staleError}</p>
      )}
      {reviewing && genericError && (
        <p role="alert" className="mt-2 text-sm text-[var(--theme-danger)]">{genericError}</p>
      )}
      {keeping && !reviewing && (
        <p role="status" className="mt-2 text-sm text-[var(--theme-text-primary)]">
          Keeping the authored order. Nothing was changed.
        </p>
      )}

      <div className="mt-3 flex flex-wrap gap-2">
        <button
          type="button"
          onClick={keepAuthoredOrder}
          data-testid="keep-authored-order"
          className="min-h-11 rounded-xl border border-[var(--theme-border)] px-4 text-sm font-bold text-[var(--theme-text-primary)] focus-visible:outline focus-visible:outline-2 focus-visible:outline-[var(--theme-focus-ring)]"
        >
          Keep authored order
        </button>
        {reviewing ? (
          <button
            type="button"
            onClick={() => mutation.mutate({ confirmed: null })}
            disabled={disabled || mutation.isPending}
            data-testid="confirm-order-correction"
            className="min-h-11 rounded-xl bg-[var(--theme-continuity-accent)] px-4 text-sm font-black text-[var(--theme-primary-action-text)] focus-visible:outline focus-visible:outline-2 focus-visible:outline-[var(--theme-focus-ring)] disabled:opacity-50"
          >
            {mutation.isPending ? 'Saving…' : 'Confirm and save corrected order'}
          </button>
        ) : (
          <button
            type="button"
            onClick={() => {
              mutation.reset()
              setKeeping(false)
              setReviewing(true)
            }}
            disabled={disabled || !proposal}
            data-testid="apply-reviewed-correction"
            className="min-h-11 rounded-xl border border-[var(--theme-continuity-accent)] px-4 text-sm font-black text-[var(--theme-continuity-accent)] focus-visible:outline focus-visible:outline-2 focus-visible:outline-[var(--theme-focus-ring)] disabled:opacity-50"
          >
            Apply reviewed correction
          </button>
        )}
      </div>

      <Modal
        isOpen={confirmationChanges !== null}
        title="Confirm waiting changes"
        onClose={() => mutation.reset()}
      >
        <div className="space-y-4">
          <p className="text-sm text-[var(--theme-text-muted)]">
            Applying this correction changes which issues wait on which. Review the new waits,
            then confirm to save. Cancel keeps the saved list exactly as it is.
          </p>
          <ul className="space-y-2" aria-label="Correction waiting changes">
            {(confirmationChanges ?? []).map((change) => (
              <li
                key={change.issue_id}
                className="rounded-xl border border-[var(--theme-border)] p-3 text-sm text-[var(--theme-text-primary)]"
              >
                {describePredecessorChange(change)}
              </li>
            ))}
          </ul>
          <div className="flex flex-wrap justify-end gap-2">
            <button
              type="button"
              onClick={() => mutation.reset()}
              disabled={mutation.isPending}
              className="min-h-11 rounded-xl border border-[var(--theme-border)] px-4 text-sm font-bold text-[var(--theme-text-primary)] disabled:opacity-50"
            >
              Cancel
            </button>
            <button
              type="button"
              onClick={() => mutation.mutate({ confirmed: confirmationChanges })}
              disabled={mutation.isPending}
              className="min-h-11 rounded-xl bg-[var(--theme-continuity-accent)] px-4 text-sm font-black text-[var(--theme-primary-action-text)] disabled:opacity-50"
            >
              {mutation.isPending ? 'Saving…' : 'Confirm and save'}
            </button>
          </div>
        </div>
      </Modal>
    </section>
  )
}

export default ReadingListOrderCorrection
