import type { CustomCBLEntry, ReadingListReader } from '../services/api-custom-cbl'
import { positionWaitText } from '../utils/readingListPosition'

interface Props {
  entries: CustomCBLEntry[]
  savedEntries?: ReadingListReader['entries']
  eligibilityPending: boolean
  name: string
  dirty: boolean
  onResume: () => void
}

function entryLabel(entry: { series_name: string; issue_number: string }): string {
  return `${entry.series_name} #${entry.issue_number}`
}

/** Authored position and saved reader eligibility are separate facts. */
export default function ReadingListPositionSummary({ entries, savedEntries, eligibilityPending, name, dirty, onResume }: Props) {
  const positionIndex = entries.findIndex((entry) => !entry.skipped && entry.status === 'unread')
  const next = entries[positionIndex]
  const read = entries.filter((entry) => entry.status === 'read' && !entry.skipped).length
  const skipped = entries.filter((entry) => entry.skipped).length
  const savedNext = savedEntries?.find((entry) => entry.issue_id === next?.issue_id)
  const eligible = savedEntries?.filter((entry) => entry.availability === 'available' && entry.status !== 'read' && !entry.skipped)
  const firstEligible = eligible?.[0]
  return (
    <div className="sticky top-3 z-20 space-y-1 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-3" data-testid="reading-list-position-summary" aria-label="Reading List position summary">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h4 className="text-sm font-bold text-[var(--theme-text-primary)]">Reading List position</h4>
        <span className="rounded-full border border-[var(--theme-border)] px-2 py-0.5 text-[10px] font-bold uppercase tracking-wider text-[var(--theme-text-muted)]">{dirty ? 'Draft' : 'Saved'}</span>
      </div>
      <p className="text-xs text-[var(--theme-text-muted)]">List {name}: {entries.length} entries in order. {read} read · {skipped} skipped.</p>
      <p className="text-xs text-[var(--theme-text-muted)]" data-testid="reading-list-position-next-unread">
        {next ? `Next unread: #${positionIndex + 1} · ${entryLabel(next)} (unread).` : 'Next unread: none; all entries are read or skipped.'}
      </p>
      {dirty && <p className="text-xs text-[var(--theme-text-muted)]">Availability reflects the saved list until you save your edits.</p>}
      <p className="text-xs text-[var(--theme-text-muted)]" data-testid="reading-list-position-eligible">
        {eligible ? `Can be rolled now: ${firstEligible ? entryLabel(firstEligible) : 'none'}${eligible.length > 1 ? ` (+${eligible.length - 1} more)` : ''}` : eligibilityPending ? 'Checking saved availability…' : 'Saved availability is unavailable.'}
      </p>
      {next && savedNext && savedNext.status !== 'read' && (
        <p className="text-xs text-[var(--theme-text-muted)]" data-testid="reading-list-position-blockers">
          {positionWaitText(savedNext) ?? (savedNext.availability === 'available' ? 'Unmet blockers: none' : null)}
        </p>
      )}
      {next && (
        <button type="button" onClick={onResume} className="min-h-11 rounded-lg border border-[var(--theme-border)] px-3 text-sm font-semibold text-[var(--theme-text-primary)]">
          Resume to current position
        </button>
      )}
    </div>
  )
}
