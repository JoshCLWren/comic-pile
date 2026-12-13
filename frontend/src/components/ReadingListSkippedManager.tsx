import { useId, useState } from 'react'
import type { CustomCBLEntry } from '../services/api-custom-cbl'
import { groupEntriesBySeries } from '../utils/seriesSkipGroups'

interface Props {
  /** Every entry in the current draft, including skipped ones (hides nothing here). */
  entries: CustomCBLEntry[]
  disabled: boolean
  /** Restore every skipped entry in one series. */
  onRestoreSeries: (threadId: number) => void
  /** Restore one exact skipped entry. */
  onRestoreEntry: (issueId: number) => void
}

/**
 * Explicit, opt-in manage/restore surface for skipped entries.
 *
 * Skipped entries are omitted from the editor's and reader's default display,
 * but they stay in the saved list with their order, history and ratings. This
 * panel is the one place that lists them, on explicit request only: a compact
 * per-series summary first, with exact-entry restore available per series.
 */
export default function ReadingListSkippedManager({
  entries,
  disabled,
  onRestoreSeries,
  onRestoreEntry,
}: Props) {
  const [open, setOpen] = useState(false)
  const panelId = useId()
  const savedPosition = new Map(entries.map((entry, index) => [entry.issue_id, index + 1]))
  const groups = groupEntriesBySeries(entries).filter((group) => group.skippedCount > 0)
  const skippedCount = groups.reduce((total, group) => total + group.skippedCount, 0)
  if (skippedCount === 0) return null
  const readSkipped = groups.reduce((total, group) => total + group.readSkippedCount, 0)
  const unreadSkipped = skippedCount - readSkipped

  return (
    <section className="rounded-xl border border-[var(--theme-border)] p-3" aria-label="Skipped entries in this list">
      <button
        type="button"
        aria-expanded={open}
        aria-controls={panelId}
        onClick={() => setOpen((value) => !value)}
        className="flex min-h-11 w-full flex-wrap items-center justify-between gap-2 text-left"
      >
        <span className="text-sm font-bold text-[var(--theme-text-primary)]">
          Manage skipped issues ({skippedCount})
        </span>
        <span className="text-xs font-semibold text-[var(--theme-text-muted)]">{open ? 'Hide skipped issues' : 'Show skipped issues'}</span>
      </button>
      <p className="mt-1 text-xs text-[var(--theme-text-muted)]">
        Skipped issues keep their saved positions, reading history and ratings. No per-issue removal is needed.
        Skipping is list-local: it does not remove issues from your collection, other lists, or the reading queue.
      </p>
      {open && (
        <div id={panelId} className="mt-3 space-y-3 border-t border-[var(--theme-border)] pt-3">
          <p className="text-xs text-[var(--theme-text-muted)]">
            {groups.length === 1 ? '1 series' : `${groups.length} series`} · {readSkipped} read, {unreadSkipped} unread. Restoring puts the issues back where they were saved.
          </p>
          <ul className="space-y-2" aria-label="Skipped series">
            {groups.map((group) => (
              <li
                key={group.threadId}
                className="rounded-lg border border-[var(--theme-border)] p-2"
                data-testid="skipped-series-group"
                data-thread-id={group.threadId}
              >
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="min-w-0">
                    <p className="break-words text-sm font-semibold text-[var(--theme-text-primary)]">{group.label}</p>
                    <p className="text-xs text-[var(--theme-text-muted)]">
                      {group.skippedCount} of {group.entryCount} skipped
                      {group.readSkippedCount > 0 ? ` · ${group.readSkippedCount} read` : ''}
                      {group.unreadSkippedCount > 0 ? ` · ${group.unreadSkippedCount} unread` : ''}
                    </p>
                  </div>
                  <button
                    type="button"
                    onClick={() => onRestoreSeries(group.threadId)}
                    disabled={disabled}
                    className="min-h-11 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-primary)] disabled:opacity-50"
                  >
                    Restore series
                  </button>
                </div>
                <ul className="mt-2 divide-y divide-[var(--theme-border)] border-t border-[var(--theme-border)]" aria-label={`Skipped issues in ${group.label}`}>
                  {group.entries.filter((entry) => entry.skipped).map((entry) => (
                    <li key={entry.issue_id} className="flex flex-wrap items-center justify-between gap-2 py-2">
                      <span className="text-xs text-[var(--theme-text-muted)]">
                        Position {savedPosition.get(entry.issue_id) ?? '?'} · {entry.series_name} #{entry.issue_number} · {entry.status === 'read' ? 'Read' : 'Unread'}
                      </span>
                      <button
                        type="button"
                        onClick={() => onRestoreEntry(entry.issue_id)}
                        disabled={disabled}
                        className="min-h-11 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-semibold text-[var(--theme-text-primary)] disabled:opacity-50"
                      >
                        Restore {entry.series_name} #{entry.issue_number}
                      </button>
                    </li>
                  ))}
                </ul>
              </li>
            ))}
          </ul>
        </div>
      )}
    </section>
  )
}
