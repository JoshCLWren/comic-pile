import { useMemo, useState } from 'react'
import type { ReadingListMode } from '../services/api-custom-cbl'
import TriStateCheckbox from './TriStateCheckbox'
import {
  graphImpact,
  splitSeriesGroups,
  type ReplaceEntry,
  type ReplacementConfirmIntent,
} from './cblReplaceReviewModel'

export type { ReplaceEntry, ReplacementConfirmIntent }

interface Props {
  listName: string
  /** Immutable owned Reading List ID the confirmation targets; kept for callers, never shown in copy. */
  listId: number
  mode: ReadingListMode
  before: ReplaceEntry[]
  after: ReplaceEntry[]
  /** Optional ID-only callback; the transactional flow uses `onConfirmWithIntent`. */
  onConfirm?: (selected: number[]) => void
  onCancel: () => void
  onUndo?: () => void
  /** Unresolved source rows reported by the preview; shown inside this panel. */
  unresolvedCount?: number
  /** Full guard-aware confirmation used by the transactional commit path. */
  onConfirmWithIntent?: (intent: ReplacementConfirmIntent) => void
  /** True while the reviewed replacement commit is in flight. */
  busy?: boolean
  /** Reader-facing failure from the last commit attempt; choices stay mounted for retry. */
  error?: string | null
}

/**
 * Exact identifiers for one review row.
 *
 * The canonical Issue ID is rendered by the caller; this adds the issue number
 * and Comic Vine issue identity so same-named runs stay distinguishable.
 */
function EntryIdentity({ entry, side }: { entry: ReplaceEntry; side: 'before' | 'after' }) {
  return (
    <>
      {entry.issueNumber ? (
        <span
          data-testid={`${side}-issue-number-${entry.comicId}`}
          className="ml-2 tabular-nums text-[10px] text-[var(--theme-text-dim)]"
        >
          #{entry.issueNumber}
        </span>
      ) : null}
      {entry.comicvineIssueId ? (
        <span
          data-testid={`${side}-cv-issue-${entry.comicId}`}
          className="ml-2 tabular-nums text-[10px] text-[var(--theme-text-dim)]"
        >
          CV {entry.comicvineIssueId}
        </span>
      ) : null}
    </>
  )
}

/**
 * Review an existing Reading List replacement against one chosen CBL source.
 *
 * The panel shows exact Issue/Comic Vine identity on both sides, distinguishes
 * source-default from already-saved selections, reports unresolved source rows,
 * keeps manual extras selected by default, and previews the reading-graph
 * impact before the reader confirms the replacement of the named owned list.
 * Dropping saved manual extras needs an explicit opt-out confirmation, so a
 * replacement can never silently discard the reader's own additions. Undo
 * restores only the list; it never touches read history.
 *
 * CBL source entries are grouped by Comic Vine volume so the reader can
 * include or exclude a whole series at once with a series-level tri-state
 * checkbox. Unchecking one issue flips its series to mixed; checking the mixed
 * series restores all of its issues.
 */
export function CblReplaceReviewPanel({
  listName,
  mode,
  before,
  after,
  onConfirm,
  onCancel,
  onUndo,
  unresolvedCount = 0,
  onConfirmWithIntent,
  busy = false,
  error = null,
}: Props) {
  const [selected, setSelected] = useState<Set<number>>(
    () => new Set(after.filter((entry) => entry.included).map((entry) => entry.comicId)),
  )
  const [confirmedOmittedKey, setConfirmedOmittedKey] = useState<string | null>(null)

  const { groups: seriesGroups, manual: manualEntries } = useMemo(
    () => splitSeriesGroups(after, selected),
    [after, selected],
  )

  const toggle = (id: number) => {
    if (busy) return
    setSelected((prev) => {
      const next = new Set(prev)
      if (next.has(id)) next.delete(id)
      else next.add(id)
      return next
    })
  }

  const toggleSeries = (groupId: string, include: boolean) => {
    if (busy) return
    const group = seriesGroups.find((g) => g.id === groupId)
    if (!group) return
    setSelected((prev) => {
      const next = new Set(prev)
      for (const entry of group.entries) {
        if (include) next.add(entry.comicId)
        else next.delete(entry.comicId)
      }
      return next
    })
  }

  const impact = useMemo(
    () => graphImpact(mode, before, selected, after),
    [mode, before, selected, after],
  )
  const selectedCount = selected.size
  const manualCount = after.filter((entry) => entry.manual).length
  const omittedManual = after.filter(
    (entry) => entry.saved && entry.manual && !selected.has(entry.comicId),
  )
  const omittedKey = omittedManual
    .map((entry) => entry.comicId)
    .sort((a, b) => a - b)
    .join(',')
  const manualRemovalConfirmed = omittedManual.length > 0 && confirmedOmittedKey === omittedKey
  const confirmBlocked = omittedManual.length > 0 && !manualRemovalConfirmed

  const confirm = () => {
    if (busy) return
    const selectedIssueIds = after
      .filter((entry) => selected.has(entry.comicId))
      .map((entry) => entry.comicId)
    onConfirm?.(selectedIssueIds)
    onConfirmWithIntent?.({
      selectedIssueIds,
      omittedManualIssueIds: omittedManual.map((entry) => entry.comicId),
      confirmManualRemovals: manualRemovalConfirmed,
    })
  }

  return (
    <section
      data-testid="cbl-replace-review"
      aria-labelledby="cbl-replace-heading"
      aria-busy={busy}
      className="space-y-3 rounded-xl border border-[var(--theme-border)] p-3"
    >
      <header className="space-y-1">
        <h3 id="cbl-replace-heading" className="text-sm font-bold text-[var(--theme-text-primary)]">
          Replace “{listName}” using this shared reading list
        </h3>
        <p className="text-xs text-[var(--theme-text-muted)]">
          Confirmation targets {listName.trim() ? `“${listName.trim()}”` : 'your Reading List'}. Read
          history, ratings, collection exclusions, and other lists are not changed.
        </p>
        <p
          data-testid="cbl-replace-preserved"
          className="text-xs text-[var(--theme-text-muted)]"
        >
          Kept issues keep their waits, skips and your manual additions.
        </p>
      </header>

      {unresolvedCount > 0 ? (
        <p
          data-testid="cbl-replace-unresolved"
          role="status"
          className="rounded-lg border border-[var(--theme-border)] p-2 text-xs text-[var(--theme-warning)]"
        >
          {unresolvedCount} source {unresolvedCount === 1 ? 'entry is' : 'entries are'} not in your
          library yet and cannot join a Reading List until resolved. They are left out of this review.
        </p>
      ) : null}

      <div className="grid gap-2 sm:grid-cols-2">
        <div>
          <h4 className="text-xs font-semibold text-[var(--theme-text-primary)]">
            Before · {before.length} saved
          </h4>
          <ul className="space-y-1 text-xs" aria-label="Before replacement">
            {before.map((entry) => (
              <li key={entry.comicId} data-testid={`before-${entry.comicId}`}>
                <span className="tabular-nums text-[var(--theme-text-dim)]">{entry.comicId}</span>{' '}
                {entry.title}
                <EntryIdentity entry={entry} side="before" />
              </li>
            ))}
          </ul>
        </div>
        <div>
          <h4 className="text-xs font-semibold text-[var(--theme-text-primary)]">
            After · {selectedCount} selected
          </h4>
          <ul className="space-y-1 text-xs" aria-label="After replacement">
            {seriesGroups.map((group) => (
              <li key={group.id} className="rounded-lg border border-[var(--theme-border)] p-2">
                <div className="flex flex-wrap items-center justify-between gap-2 mb-2">
                  <div className="flex items-center gap-2">
                    <TriStateCheckbox
                      checked={group.state === 'checked'}
                      indeterminate={group.state === 'indeterminate'}
                      disabled={busy}
                      label={`Include ${group.label} series`}
                      onChange={(include) => toggleSeries(group.id, include)}
                    />
                    <span className="min-w-0 flex-1 truncate text-sm font-bold text-[var(--theme-text-primary)]">
                      {group.label}
                    </span>
                    <span className="shrink-0 text-xs text-[var(--theme-text-muted)]">
                      {group.selectedCount} of {group.entries.length} selected
                    </span>
                  </div>
                </div>
                <ul className="space-y-1 mt-2 pl-4 border-l border-[var(--theme-border)]">
                  {group.entries.map((entry) => (
                    <li key={entry.comicId} data-testid={`after-${entry.comicId}`}>
                      <label className="flex items-start gap-2">
                        <input
                          type="checkbox"
                          checked={selected.has(entry.comicId)}
                          disabled={busy}
                          onChange={() => toggle(entry.comicId)}
                          aria-label={`Include ${entry.title} (Issue ${entry.comicId})`}
                          data-testid={`toggle-${entry.comicId}`}
                          className="mt-0.5 h-4 w-4"
                        />
                        <span>
                          <span className="tabular-nums text-[var(--theme-text-dim)]">{entry.comicId}</span>{' '}
                          {entry.title}
                          <EntryIdentity entry={entry} side="after" />
                          {entry.position != null ? (
                            <span
                              data-testid={`position-${entry.comicId}`}
                              className="ml-2 tabular-nums text-[10px] text-[var(--theme-text-muted)]"
                            >
                              pos {entry.position + 1}
                            </span>
                          ) : null}
                          {entry.defaultIncluded ? (
                            <span
                              data-testid={`default-${entry.comicId}`}
                              className="ml-2 rounded-full border border-[var(--theme-border)] px-2 py-0.5 text-[10px] font-bold uppercase tracking-wider text-[var(--theme-text-dim)]"
                            >
                              default
                            </span>
                          ) : null}
                          {entry.saved ? (
                            <span
                              data-testid={`saved-${entry.comicId}`}
                              className="ml-2 rounded-full border border-[var(--theme-border)] px-2 py-0.5 text-[10px] font-bold uppercase tracking-wider text-[var(--theme-text-dim)]"
                            >
                              saved
                            </span>
                          ) : null}
                          {entry.manual ? (
                            <span data-testid={`manual-${entry.comicId}`}> (manual)</span>
                          ) : null}
                        </span>
                      </label>
                    </li>
                  ))}
                </ul>
              </li>
            ))}
            {manualEntries.length > 0 && (
              <li className="rounded-lg border border-[var(--theme-border)] p-2">
                <div className="flex items-center gap-2 mb-2">
                  <span className="text-base font-bold text-[var(--theme-text-primary)]">
                    Manual additions
                  </span>
                </div>
                <ul className="space-y-1">
                  {manualEntries.map((entry) => (
                    <li key={entry.comicId} data-testid={`after-${entry.comicId}`}>
                      <label className="flex items-start gap-2">
                        <input
                          type="checkbox"
                          checked={selected.has(entry.comicId)}
                          disabled={busy}
                          onChange={() => toggle(entry.comicId)}
                          aria-label={`Include ${entry.title} (Issue ${entry.comicId})`}
                          data-testid={`toggle-${entry.comicId}`}
                          className="mt-0.5 h-4 w-4"
                        />
                        <span>
                          <span className="tabular-nums text-[var(--theme-text-dim)]">{entry.comicId}</span>{' '}
                          {entry.title}
                          <EntryIdentity entry={entry} side="after" />
                          {entry.position != null ? (
                            <span
                              data-testid={`position-${entry.comicId}`}
                              className="ml-2 tabular-nums text-[10px] text-[var(--theme-text-muted)]"
                            >
                              pos {entry.position + 1}
                            </span>
                          ) : null}
                          {entry.saved ? (
                            <span
                              data-testid={`saved-${entry.comicId}`}
                              className="ml-2 rounded-full border border-[var(--theme-border)] px-2 py-0.5 text-[10px] font-bold uppercase tracking-wider text-[var(--theme-text-dim)]"
                            >
                              saved
                            </span>
                          ) : null}
                          {entry.manual ? (
                            <span data-testid={`manual-${entry.comicId}`}> (manual)</span>
                          ) : null}
                        </span>
                      </label>
                    </li>
                  ))}
                </ul>
              </li>
            )}
          </ul>
        </div>
      </div>

      {manualCount > 0 ? (
        <p className="text-xs text-[var(--theme-text-muted)]">
          {manualCount} saved {manualCount === 1 ? 'entry is' : 'entries are'} not in this shared reading list.
          Kept checked so the replacement never silently drops your own additions.
        </p>
      ) : null}

      {omittedManual.length > 0 ? (
        <div
          data-testid="cbl-replace-manual-removal"
          className="space-y-1 rounded-lg border border-[var(--theme-border)] p-2 text-xs text-[var(--theme-text-muted)]"
        >
          <p className="font-semibold text-[var(--theme-text-primary)]">
            {omittedManual.length} saved manual{' '}
            {omittedManual.length === 1 ? 'entry is' : 'entries are'} about to be dropped
          </p>
          <ul className="space-y-1" aria-label="Manual entries to be dropped">
            {omittedManual.map((entry) => (
              <li key={entry.comicId} className="tabular-nums text-[var(--theme-text-dim)]">
                {entry.comicId} · {entry.title}
              </li>
            ))}
          </ul>
          <label className="flex items-start gap-2">
            <input
              type="checkbox"
              data-testid="confirm-manual-removal"
              checked={manualRemovalConfirmed}
              disabled={busy}
              onChange={() =>
                setConfirmedOmittedKey(manualRemovalConfirmed ? null : omittedKey)
              }
              aria-label="Confirm removal of saved manual entries"
              className="mt-0.5 h-4 w-4"
            />
            <span>I understand these saved manual entries will be removed from this list.</span>
          </label>
        </div>
      ) : null}

      <div
        data-testid="cbl-replace-graph-impact"
        className="rounded-lg border border-[var(--theme-border)] p-2 text-xs text-[var(--theme-text-muted)]"
      >
        <p className="font-semibold text-[var(--theme-text-primary)]">Reading graph impact</p>
        <p>
          Waits-on links: {impact.beforeEdges} → {impact.afterEdges}
          {impact.newlyBlocked > 0 ? ` · ${impact.newlyBlocked} gain a wait` : ''}
          {impact.newlyFreed > 0 ? ` · ${impact.newlyFreed} lose every wait` : ''}
        </p>
      </div>

      {error ? (
        <div
          data-testid="cbl-replace-error"
          className="space-y-1 rounded-lg border border-[var(--theme-danger)]/60 p-2 text-xs text-[var(--theme-danger)]"
        >
          <p role="alert" className="font-semibold">{error}</p>
          <p className="text-[var(--theme-text-muted)]">
            Your choices are still here. Confirm replacement again to retry the same save.
          </p>
        </div>
      ) : null}

      <div className="flex flex-wrap gap-2">
        <button
          type="button"
          data-testid="confirm-replace"
          onClick={confirm}
          disabled={busy || selectedCount === 0 || confirmBlocked}
          aria-busy={busy}
          className="min-h-10 rounded-lg bg-[var(--theme-continuity-accent)] px-3 text-sm font-black text-[var(--theme-primary-action-text)] disabled:opacity-50"
        >
          {busy ? 'Replacing Reading List…' : 'Confirm replacement of this list'}
        </button>
        <button
          type="button"
          data-testid="cancel-replace"
          onClick={onCancel}
          disabled={busy}
          className="min-h-10 rounded-lg border border-[var(--theme-border)] px-3 text-sm font-bold text-[var(--theme-text-primary)] disabled:opacity-50"
        >
          Cancel
        </button>
        {onUndo ? (
          <button
            type="button"
            data-testid="undo-replace"
            onClick={onUndo}
            disabled={busy}
            className="min-h-10 rounded-lg border border-[var(--theme-border)] px-3 text-sm font-bold text-[var(--theme-text-primary)] disabled:opacity-50"
          >
            Undo replacement
          </button>
        ) : null}
      </div>
    </section>
  )
}

export default CblReplaceReviewPanel
