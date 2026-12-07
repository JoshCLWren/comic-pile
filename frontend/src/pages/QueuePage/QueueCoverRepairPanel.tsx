import type { CoverRepairProgress, CoverRepairSummary } from './coverRepairRun'
import type { QueueBrowseFilter } from '../../types'
import { useQueueCoverRepair, type QueueCoverRepair as QueueCoverRepairState } from './useQueueCoverRepair'

function plural(count: number, word: string): string {
  return `${count} ${word}${count === 1 ? '' : 's'}`
}

function describeProgress(progress: CoverRepairProgress | null): string {
  if (!progress || progress.phase === 'scanning') return 'Finding comics missing covers…'
  const done = `${plural(progress.refreshed, 'cover')} refreshed, ${progress.remaining} left in this pass`
  if (progress.phase === 'waiting') {
    return `ComicVine asked us to slow down. Waiting ${progress.waitSeconds ?? 0}s… (${done})`
  }
  return `Refreshing ${progress.current ?? ''} (${done})`
}

function describeSummary(summary: CoverRepairSummary): string {
  const parts = [`Refreshed ${plural(summary.refreshed, 'comic')}.`]
  if (summary.message) {
    return summary.refreshed > 0 ? `${summary.message} ${parts[0]}` : summary.message
  }
  if (summary.failed > 0) parts.push(`${summary.failed} failed; run it again later to retry them.`)
  if (summary.skipped > 0) parts.push(`${summary.skipped} lost their ComicVine match and need mapping again.`)
  if (summary.stillMissing != null && summary.stillMissing > 0) {
    parts.push(`${plural(summary.stillMissing, 'mapped comic')} still ha${summary.stillMissing === 1 ? 's' : 've'} no cover on ComicVine.`)
  }
  if (summary.unreached != null && summary.unreached > 0) {
    parts.push(`${plural(summary.unreached, 'more mapped comic')} in very long series ${summary.unreached === 1 ? 'was' : 'were'} not reached; open those series to refresh them.`)
  }
  if (summary.scanIncomplete) {
    parts.push('The series list was too long to read in full, so some comics may not have been checked; run it again afterwards.')
  }
  if (summary.status === 'cancelled') parts.unshift('Stopped.')
  return parts.join(' ')
}

/**
 * Bulk "Repair all missing covers" for the Queue missing-cover filter (#6381).
 * Stay on the Queue page while it runs; leaving is safe and a rerun resumes.
 */
export default function QueueCoverRepairPanel({ repair }: { repair: QueueCoverRepairState }) {
  const { isRunning, progress, summary, error, start, cancel } = repair
  return (
    <section
      className="surface-panel rounded-lg border border-[var(--theme-border)] p-3 space-y-2"
      data-testid="queue-cover-repair"
      aria-label="Repair missing covers"
    >
      <div className="flex flex-wrap items-center justify-between gap-3">
        <p className="text-xs text-[var(--theme-text-muted)]">
          Refresh ComicVine details for every mapped comic below that has no cover. Stay on the Queue page while it runs; about three comics a minute.
        </p>
        {isRunning ? (
          <button
            type="button"
            onClick={cancel}
            className="min-h-11 sm:min-h-9 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)]"
            data-testid="queue-cover-repair-cancel"
          >
            Stop
          </button>
        ) : (
          <button
            type="button"
            onClick={start}
            className="min-h-11 sm:min-h-9 rounded-lg bg-[var(--theme-primary-action)] px-3 text-xs font-bold text-[var(--theme-primary-action-text)] hover:bg-[var(--theme-primary-action-hover)]"
            data-testid="queue-cover-repair-start"
          >
            Repair all missing covers
          </button>
        )}
      </div>
      {isRunning && (
        <p className="text-xs text-[var(--theme-text-primary)]" role="status" data-testid="queue-cover-repair-progress">
          {describeProgress(progress)}
        </p>
      )}
      {!isRunning && summary && (
        <p
          className={`text-xs ${summary.status === 'stopped' ? 'text-[var(--theme-error)]' : 'text-[var(--theme-text-primary)]'}`}
          role={summary.status === 'stopped' ? 'alert' : 'status'}
          data-testid="queue-cover-repair-summary"
        >
          {describeSummary(summary)}
        </p>
      )}
      {!isRunning && error && (
        <p className="text-xs text-[var(--theme-error)]" role="alert">{error}</p>
      )}
    </section>
  )
}

/**
 * Queue route slot: owns the run so it survives filter changes, and shows the
 * panel only in the missing-cover filter or while a run is in progress.
 */
export function QueueCoverRepair({ browseFilter }: { browseFilter: QueueBrowseFilter }) {
  const repair = useQueueCoverRepair()
  if (browseFilter !== 'missing_cover' && !repair.isRunning) return null
  return <QueueCoverRepairPanel repair={repair} />
}
