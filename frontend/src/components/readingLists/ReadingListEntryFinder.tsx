interface Props {
  search: string
  onSearchChange: (value: string) => void
  jumpPosition: string
  onJumpPositionChange: (value: string) => void
  onJump: () => void
  /** Saved entries, skipped ones included; bounds the saved-position jump. */
  entryCount: number
  /** Entries the current search shows; skipped entries never match. */
  matchedCount: number
  skippedCount: number
  currentPage: number
  pageCount: number
  onPage: (page: number) => void
}

/**
 * Search, saved-position jump and paging for the Reading List editor.
 *
 * Skipped entries are hidden from the editor's sequence but keep their saved
 * positions, so the jump accepts any saved position while the counts describe
 * only the entries shown.
 */
export default function ReadingListEntryFinder({
  search,
  onSearchChange,
  jumpPosition,
  onJumpPositionChange,
  onJump,
  entryCount,
  matchedCount,
  skippedCount,
  currentPage,
  pageCount,
  onPage,
}: Props) {
  const position = Number(jumpPosition)
  const canJump = Number.isSafeInteger(position) && position >= 1 && position <= entryCount
  return (
    <>
      <label className="block text-sm text-[var(--theme-text-primary)]">
        Find an issue already in this list
        <input
          type="search"
          aria-label="Find an issue in this reading list"
          value={search}
          onChange={(event) => onSearchChange(event.target.value)}
          placeholder="Search titles or issue numbers"
          className="mt-1 min-h-11 w-full rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 text-sm text-[var(--theme-text-primary)]"
        />
      </label>
      <div className="flex flex-wrap items-end gap-2">
        <label className="text-sm text-[var(--theme-text-primary)]">
          Jump to position
          <input
            aria-label="Jump to reading list position"
            type="number"
            inputMode="numeric"
            min={1}
            max={entryCount}
            value={jumpPosition}
            onChange={(event) => onJumpPositionChange(event.target.value)}
            className="mt-1 block min-h-11 w-28 rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 text-sm"
          />
        </label>
        <button type="button" disabled={!canJump} onClick={onJump} className="min-h-11 rounded-lg border border-[var(--theme-border)] px-4 text-sm font-semibold text-[var(--theme-text-primary)] disabled:opacity-40">Go to position</button>
      </div>
      <p aria-live="polite" className="text-xs text-[var(--theme-text-muted)]">
        {matchedCount} {matchedCount === 1 ? 'issue' : 'issues'} shown · Page {currentPage + 1} of {pageCount}{skippedCount > 0 ? ` · ${skippedCount} skipped hidden` : ''}
      </p>
      <div className="flex items-center justify-between gap-2">
        <button type="button" onClick={() => onPage(currentPage - 1)} disabled={currentPage === 0} className="min-h-11 rounded-lg border border-[var(--theme-border)] px-3 text-sm font-semibold disabled:opacity-40">Previous 30</button>
        <button type="button" onClick={() => onPage(currentPage + 1)} disabled={currentPage >= pageCount - 1} className="min-h-11 rounded-lg border border-[var(--theme-border)] px-3 text-sm font-semibold disabled:opacity-40">Next 30</button>
      </div>
    </>
  )
}
