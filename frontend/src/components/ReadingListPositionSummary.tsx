import { useMemo } from 'react'
import type { CustomCBLEntry } from '../services/api-custom-cbl'
import { summarizeReadingListPosition } from '../utils/readingListPosition'

interface Props {
  entries: CustomCBLEntry[]
  requirements: Map<number, number[]>
  /** Persisted entries and requirements, used to state saved eligibility. */
  persistedEntries: CustomCBLEntry[] | null
  persistedRequirements: Map<number, number[]> | null
  name: string
  dirty: boolean
  nameFor: (issueId: number) => string
  /** Jumps to the current position (the first unread entry in authored order). */
  onResume: () => void
}

function entryLabel(entry: { series_name: string; issue_number: string }): string {
  return `${entry.series_name} #${entry.issue_number}`
}

function nextUnreadIssueId(
  summary: { index: number } | null,
  entries: CustomCBLEntry[],
): number | null {
  if (!summary || summary.index < 0 || summary.index >= entries.length) return null
  return entries[summary.index]?.issue_id ?? null
}

function nextUnreadText(
  summary: { index: number } | null,
  entries: CustomCBLEntry[],
): string | null {
  if (!summary || summary.index < 0 || summary.index >= entries.length) return null
  const entry = entries[summary.index]
  if (!entry) return null
  return `Next unread: #${summary.index + 1} · ${entryLabel(entry)} (${entry.status}).`
}

/**
 * Persistent Reading List position summary: list name, progress, next
 * unread in authored order, actually eligible entries, and the real unmet
 * blockers of the current position. Draft and saved eligibility are both
 * shown when they differ.
 */
export default function ReadingListPositionSummary({
  entries,
  requirements,
  persistedEntries,
  persistedRequirements,
  name,
  dirty,
  nameFor,
  onResume,
}: Props) {
  const positionSummary = useMemo(
    () => summarizeReadingListPosition(entries, requirements),
    [entries, requirements],
  )
  const savedPositionSummary = useMemo(
    () => (persistedEntries && persistedRequirements
      ? summarizeReadingListPosition(persistedEntries, persistedRequirements)
      : null),
    [persistedEntries, persistedRequirements],
  )
  const eligibleNowLabels = positionSummary.eligibleIndices
    .filter((index) => (entries[index]?.status ?? 'read') === 'unread')
    .map((index) => entryLabel(entries[index]!))
  const positionBlockerLabels = positionSummary.unmetBlockers.map((issueId) => nameFor(issueId))
  const draftNextUnreadText = nextUnreadText(positionSummary, entries) ?? 'Next unread: none; all entries are read or skipped.'
  // State the saved next unread only when it differs from the draft, so a
  // stale persisted snapshot never reintroduces an old label.
  const draftNextUnreadId = nextUnreadIssueId(positionSummary, entries)
  const savedNextUnreadId = nextUnreadIssueId(savedPositionSummary, persistedEntries ?? [])
  const savedNextUnreadText = savedNextUnreadId !== null && savedNextUnreadId !== draftNextUnreadId
    ? nextUnreadText(savedPositionSummary, persistedEntries ?? [])
    : null
  return (
    <div className="space-y-1 rounded-xl border border-[var(--theme-border)] p-3" data-testid="reading-list-position-summary" aria-label="Reading List position summary">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h4 className="text-sm font-bold text-[var(--theme-text-primary)]">Reading List position</h4>
        <span className="rounded-full border border-[var(--theme-border)] px-2 py-0.5 text-[10px] font-bold uppercase tracking-wider text-[var(--theme-text-muted)]">{dirty ? 'Draft' : 'Saved'}</span>
      </div>
      <p className="text-xs text-[var(--theme-text-muted)]">List {name}: {entries.length} entries in order.</p>
      <p className="text-xs text-[var(--theme-text-muted)]" data-testid="reading-list-position-next-unread">{draftNextUnreadText}</p>
      {savedNextUnreadText && (
        <p className="text-xs text-[var(--theme-text-muted)]" data-testid="reading-list-position-next-unread-saved">{savedNextUnreadText}</p>
      )}
      <p className="text-xs text-[var(--theme-text-muted)]" data-testid="reading-list-position-eligible">
        Eligible now: {eligibleNowLabels.join(', ') || 'none'}
      </p>
      <p className="text-xs text-[var(--theme-text-muted)]" data-testid="reading-list-position-blockers">
        {positionBlockerLabels.length > 0
          ? `Unmet blockers: ${positionBlockerLabels.join(', ')}`
          : 'Unmet blockers: none'}
      </p>
      <button type="button" onClick={onResume} className="min-h-11 rounded-lg border border-[var(--theme-border)] px-3 text-sm font-semibold text-[var(--theme-text-primary)]">
        Resume to current position
      </button>
    </div>
  )
}
