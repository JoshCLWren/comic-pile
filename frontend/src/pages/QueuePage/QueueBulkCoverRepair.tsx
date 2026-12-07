import type { BulkCoverRepairProgress } from './bulkCoverRepair'
import { useBulkCoverRepair } from './useBulkCoverRepair'

function repairSummary(state: BulkCoverRepairProgress): string {
  const parts = [`${state.repaired} repaired`]
  if (state.attempts > 0) {
    parts.push(`${state.attempts} refresh request${state.attempts === 1 ? '' : 's'}`)
  }
  if (state.withoutCover > 0) parts.push(`${state.withoutCover} without provider art`)
  if (state.failed > 0) parts.push(`${state.failed} failed`)
  return parts.join(' · ')
}

function progressText(state: BulkCoverRepairProgress): string {
  if (state.status === 'running') {
    if (state.pass === 0) {
      return 'Reading the missing-cover Queue…'
    }
    if (state.waitingForSeconds != null) {
      return `Waiting ${state.waitingForSeconds}s for ComicVine. ${repairSummary(state)}.`
    }
    return `Repairing covers — pass ${state.pass}: ${repairSummary(state)}; ${state.remaining} still missing.`
  }
  if (state.message) {
    return state.status === 'cancelled' ? `${state.message} ${repairSummary(state)}.` : state.message
  }
  return repairSummary(state)
}

/**
 * Bulk cover repair for the Queue's missing-cover filter (#6381).
 *
 * The action is rendered only while that filter is active. It drives the
 * existing exact-issue `metadata:refresh` endpoint one request at a time, shows
 * progress, and lets the reader cancel; the missing-cover filter itself is the
 * durable source of truth, so reopening the Queue and pressing the action again
 * resumes the repair without stored progress.
 */
export default function QueueBulkCoverRepair() {
  const repair = useBulkCoverRepair()
  const statusTone =
    repair.status === 'failed' || repair.status === 'stopped'
      ? 'text-[var(--theme-error)]'
      : 'text-[var(--theme-text-muted)]'

  return (
    <section
      className="surface-panel rounded-lg border border-[var(--theme-border)] p-3 space-y-2"
      data-testid="queue-bulk-cover-repair"
      aria-label="Repair missing covers"
    >
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="min-w-0">
          <h2 className="text-sm font-bold text-[var(--theme-text-primary)]">
            Repair all missing covers
          </h2>
          <p className="text-xs text-[var(--theme-text-muted)]">
            Refreshes comics with a confirmed ComicVine match but no stored art, one at a
            time. Unmapped comics are skipped.
          </p>
        </div>
        {repair.isRunning ? (
          <button
            type="button"
            onClick={repair.cancel}
            className="action-quiet inline-flex min-h-11 sm:min-h-9 items-center justify-center rounded-lg px-3 text-xs font-bold"
            data-testid="queue-bulk-cover-cancel"
          >
            Cancel
          </button>
        ) : (
          <button
            type="button"
            onClick={repair.start}
            className="action-quiet inline-flex min-h-11 sm:min-h-9 items-center justify-center rounded-lg px-3 text-xs font-bold"
            data-testid="queue-bulk-cover-start"
          >
            {repair.status === 'idle' ? 'Repair covers' : 'Repair again'}
          </button>
        )}
      </div>
      {repair.status !== 'idle' && (
        <p
          role="status"
          aria-live="polite"
          className={`text-xs ${statusTone}`}
          data-testid="queue-bulk-cover-status"
        >
          {progressText(repair)}
        </p>
      )}
    </section>
  )
}
