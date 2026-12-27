import { useId, useMemo } from 'react'
import type { CustomCBLEntry } from '../services/api-custom-cbl'
import { groupEntriesBySeries } from '../utils/seriesSkipGroups'
import TriStateCheckbox from './TriStateCheckbox'

interface Props {
  /** Every entry currently in the saved Reading List draft. */
  entries: CustomCBLEntry[]
  /** Disable both series and per-issue controls while a write is in flight. */
  disabled: boolean
  /** Apply one skip/restore choice to every entry in a series. */
  onSeriesSkipChange: (threadId: number, skipped: boolean) => void
}

/**
 * Skip or restore every issue in one series without leaving the saved-list editor.
 *
 * The tri-state checkbox mirrors the CBL creation flow: skipping one issue shows
 * a mixed series control, and clicking that mixed control skips the rest of the
 * volume at once. Per-issue settings still override an individual entry.
 *
 * Skipping is list-local: skipped issues keep their place, order, reading
 * history and ratings, stay in the list, and never affect other lists or the
 * reading queue. They are hidden from the displayed sequence below until
 * restored; manage them from the skipped-issues panel.
 *
 * @param props - Draft entries, disabled state, and the series choice handler.
 * @returns The series-level skip controls.
 */
export default function ReadingListSeriesSkipControls({
  entries,
  disabled,
  onSeriesSkipChange,
}: Props) {
  const groups = useMemo(() => groupEntriesBySeries(entries), [entries])
  const headingId = useId()

  if (groups.length === 0) return null

  return (
    <section
      className="space-y-2 rounded-xl border border-[var(--theme-border)] p-3"
      aria-labelledby={headingId}
      data-testid="series-skip-controls"
    >
      <div className="flex flex-wrap items-baseline justify-between gap-2">
        <h4
          id={headingId}
          className="text-sm font-bold text-[var(--theme-text-primary)]"
        >
          Skip or restore a whole series
        </h4>
        <span className="text-xs text-[var(--theme-text-muted)]">
          Skipped issues hide from this list; no per-issue removal is needed.
        </span>
      </div>
      <p className="text-xs text-[var(--theme-text-muted)]">
        Skipping is list-local: it does not remove issues from your collection, other lists, or My Comics, and it never touches reading history or ratings.
      </p>
      <ul className="grid grid-cols-1 gap-2 sm:grid-cols-2">
        {groups.map((group) => (
          <li
            key={group.threadId}
            className="flex min-w-0 flex-col gap-1 rounded-lg border border-[var(--theme-border)] p-2"
            data-testid="series-skip-group"
            data-thread-id={group.threadId}
          >
            <div className="flex min-w-0 flex-wrap items-center justify-between gap-x-2 gap-y-1">
              <div className="flex min-w-0 shrink grow basis-full items-center gap-2 sm:basis-0">
                <TriStateCheckbox
                  checked={group.skippedCount === group.entryCount}
                  indeterminate={group.skippedCount > 0 && group.skippedCount < group.entryCount}
                  disabled={disabled}
                  label={`Skip ${group.label} series in this list`}
                  onChange={(skip) => onSeriesSkipChange(group.threadId, skip)}
                />
                <span className="min-w-0 break-words text-sm font-semibold text-[var(--theme-text-primary)]">
                  {group.label}
                </span>
              </div>
              <span className="min-w-0 break-words text-xs text-[var(--theme-text-muted)]">
                {group.skippedCount} of {group.entryCount} skipped in this list
              </span>
            </div>
            {group.fullySkipped && (
              <p className="text-xs text-[var(--theme-text-muted)]">
                All {group.entryCount} issues skipped in this list — no per-issue removal needed.
              </p>
            )}
          </li>
        ))}
      </ul>
    </section>
  )
}
