import { memo, useEffect, useRef, useState } from 'react'
import { XMarkIcon } from '@heroicons/react/24/outline'
import OverflowMenu, { type OverflowMenuItem } from '../../components/OverflowMenu'
import type { QueueBrowseFilter } from '../../types'
import type { QueueSortBy } from './useQueueFilters'
import { QueueTagFilterControl } from './QueueTagFilterControl'

const SEARCH_DEBOUNCE_MS = 400

const BROWSE_FILTERS: readonly { value: QueueBrowseFilter; label: string }[] = [
  { value: 'all', label: 'All' },
  { value: 'unmapped', label: 'Not matched' },
  { value: 'missing_cover', label: 'Missing covers' },
  { value: 'upcoming', label: 'Upcoming' },
  { value: 'blocked', label: 'Blocked' },
  { value: 'ready', label: 'Ready to read' },
]

interface QueueControlsProps {
  activeCount: number
  /** Settled N of M count, or the loader's explicit updating/error state. */
  resultCountText: string
  shuffleDisabled: boolean
  shufflePending: boolean
  onShuffle: () => void
  /** Opens the one add flow: ComicVine search, with a typed-form fallback inside it. */
  onAddSeries: () => void
  onBulkMapSeries: () => void
  /**
   * True when no unmapped series are available for bulk mapping. The bulk
   * action stays visible but disabled so phones and desktops agree.
   */
  bulkMapDisabled?: boolean
  sortBy: QueueSortBy
  onSortChange: (next: QueueSortBy) => void
  browseFilter: QueueBrowseFilter
  onBrowseFilterChange: (next: QueueBrowseFilter) => void
  /** Selected effective-tag ids for the queue tag filter (#8277). */
  tagIds: readonly number[]
  /** Reader-facing message when the 20-tag selection bound is hit. */
  tagLimitMessage?: string | null
  onToggleTag: (tagId: number) => void
  onClearTags: () => void
  searchQuery: string
  onSearchChange: (next: string) => void
  /** Removed series count from the active Queue response; the jump hides at 0 (#7726). */
  removedCount?: number
  /** Opens the removed shelf and loads its rows on the first tap (#7726). */
  onOpenRemoved?: () => void
}

/**
 * Header, sort selector, search input and the two header actions for the
 * Queue page. Receives only presentational props and renders the well-known
 * selectors (`Add series`, the `More` menu, sort buttons, the effective-tag
 * filter trigger (#8277), search box, etc.) without owning any of the
 * underlying query or mutation state.
 *
 * There is exactly one add control per viewport: the header `Add series`
 * button on md+ and the page's floating action button on phones. Both open the
 * same ComicVine-first flow; maintenance actions (matching, shuffle, removed)
 * live behind the quiet `More` menu instead of competing with it.
 *
 * Search input is locally owned and debounced so that every keystroke does
 * not trigger a parent re-render or a new queue query. The parent only
 * receives the committed value after {@link SEARCH_DEBOUNCE_MS}.
 */
function QueueControlsInner({
  activeCount,
  resultCountText,
  shuffleDisabled,
  shufflePending,
  onShuffle,
  onAddSeries,
  onBulkMapSeries,
  bulkMapDisabled = false,
  sortBy,
  onSortChange,
  browseFilter,
  onBrowseFilterChange,
  tagIds,
  tagLimitMessage,
  onToggleTag,
  onClearTags,
  searchQuery,
  onSearchChange,
  removedCount = 0,
  onOpenRemoved,
}: QueueControlsProps) {
  const [localValue, setLocalValue] = useState(searchQuery)
  const debounceRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  const lastCommittedRef = useRef(searchQuery)
  const searchInputRef = useRef<HTMLInputElement>(null)

  const clearPendingSearch = () => {
    if (debounceRef.current) {
      clearTimeout(debounceRef.current)
      debounceRef.current = null
    }
  }

  const commitSearch = (value: string) => {
    clearPendingSearch()
    lastCommittedRef.current = value
    onSearchChange(value)
  }

  const clearSearch = () => {
    clearPendingSearch()
    lastCommittedRef.current = ''
    setLocalValue('')
    onSearchChange('')
    searchInputRef.current?.focus()
  }

  // Sync only external search changes (for example a parent reset). The echo
  // of this input's own debounced commit must not overwrite characters typed
  // after the timer fired (issue #8100).
  useEffect(() => {
    if (searchQuery === lastCommittedRef.current) return
    lastCommittedRef.current = searchQuery
    setLocalValue(searchQuery)
  }, [searchQuery])

  useEffect(() => {
    return () => {
      if (debounceRef.current) clearTimeout(debounceRef.current)
    }
  }, [])

  const moreItems: OverflowMenuItem[] = [
    {
      key: 'match-series',
      label: 'Match series to ComicVine',
      ariaLabel: 'Match series to ComicVine',
      description: 'Link series in My Comics to their ComicVine volumes',
      onSelect: onBulkMapSeries,
      disabled: bulkMapDisabled,
    },
    {
      key: 'shuffle',
      label: 'Shuffle',
      ariaLabel: 'Shuffle',
      description: 'Randomize the order of My Comics',
      onSelect: onShuffle,
      disabled: shuffleDisabled || shufflePending,
    },
  ]
  if (onOpenRemoved && removedCount > 0) {
    moreItems.push({
      key: 'removed',
      label: `Removed (${removedCount})`,
      ariaLabel: `Removed (${removedCount})`,
      description: 'Open series removed from My Comics',
      onSelect: onOpenRemoved,
    })
  }

  return (
    <header className="cover-wall-backing space-y-3 md:space-y-4 px-2">
      <div className="flex flex-wrap justify-between items-start gap-2 md:gap-4">
        <div className="min-w-0">
          <h1 className="text-2xl font-black leading-tight text-[var(--theme-text-primary)] mb-1">
            My Comics
          </h1>
          <p className="text-base font-semibold text-[var(--theme-text-muted)]">
            Your upcoming comics
          </p>
        </div>
        <div className="flex flex-wrap items-center justify-end gap-1.5 md:gap-2 shrink-0">
          <button
            type="button"
            onClick={onAddSeries}
            className="hidden md:flex h-12 px-5 rounded-xl bg-[var(--theme-primary-action)] font-black text-[var(--theme-primary-action-text)] whitespace-nowrap hover:bg-[var(--theme-primary-action-hover)] items-center gap-2"
            data-testid="queue-add-series-desktop"
          >
            <svg className="w-5 h-5" fill="none" stroke="currentColor" viewBox="0 0 24 24" aria-hidden="true">
              <path strokeLinecap="round" strokeLinejoin="round" strokeWidth={2} d="M12 4v16m8-8H4" />
            </svg>
            Add series
          </button>
          <OverflowMenu
            label="More"
            items={moreItems}
            triggerTestId="queue-more-actions"
            triggerContent={<span>More</span>}
            triggerClassName="action-quiet h-9 md:h-12 px-3 md:px-5 rounded-xl text-sm font-bold whitespace-nowrap"
          />
        </div>
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <div className="flex items-center gap-1">
          {(['position', 'alphabetical', 'created'] as const).map((sort) => (
            <button
              key={sort}
              type="button"
              onClick={() => onSortChange(sort)}
              aria-pressed={sortBy === sort}
              className={`px-2.5 md:px-3 py-1.5 rounded-lg text-xs font-semibold transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] ${
                sortBy === sort
                  ? 'bg-[var(--theme-bg-panel)] text-[var(--theme-comic-accent)] border border-[var(--theme-comic-accent)]/40'
                  : 'action-quiet'
              }`}
            >
              {sort === 'position' ? 'Position' : sort === 'alphabetical' ? 'Title' : 'Recently added'}
            </button>
          ))}
        </div>
        <div
          className="flex flex-wrap items-center gap-1"
          role="group"
          aria-label="Filter comics"
          data-testid="queue-browse-filter"
        >
          {BROWSE_FILTERS.map((filter) => (
            <button
              key={filter.value}
              type="button"
              onClick={() => onBrowseFilterChange(filter.value)}
              aria-pressed={browseFilter === filter.value}
              className={`px-2.5 md:px-3 py-1.5 rounded-lg text-xs font-semibold transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] ${
                browseFilter === filter.value
                  ? 'bg-[var(--theme-bg-panel)] text-[var(--theme-comic-accent)] border border-[var(--theme-comic-accent)]/40'
                  : 'action-quiet'
              }`}
            >
              {filter.label}
            </button>
          ))}
          <QueueTagFilterControl
            tagIds={tagIds}
            tagLimitMessage={tagLimitMessage}
            onToggleTag={onToggleTag}
            onClearTags={onClearTags}
          />
        </div>
        <div className="relative w-full md:w-auto">
          <input
            ref={searchInputRef}
            type="text"
            value={localValue}
            aria-label="Search series"
            onChange={(e) => {
              const next = e.target.value
              setLocalValue(next)
              clearPendingSearch()
              debounceRef.current = setTimeout(() => {
                debounceRef.current = null
                lastCommittedRef.current = next
                onSearchChange(next)
              }, SEARCH_DEBOUNCE_MS)
            }}
            onKeyDown={(e) => {
              if (e.key === 'Enter') {
                commitSearch(localValue)
              } else if (e.key === 'Escape' && (localValue !== '' || searchQuery !== '')) {
                // #3539: Escape belongs to the search field while focus is in
                // it. Clear immediately (no debounce) and keep focus here so
                // the reader can type a new query without reaching for
                // the pointer.
                e.preventDefault()
                clearSearch()
              }
            }}
            onBlur={() => {
              if (localValue !== searchQuery) {
                commitSearch(localValue)
              } else {
                clearPendingSearch()
              }
            }}
            placeholder="Search..."
            className={`h-9 pl-3 rounded-lg text-xs form-control w-full md:w-64 ${localValue ? 'pr-9' : 'pr-3'}`}
          />
          {localValue && (
            <button
              type="button"
              aria-label="Clear search"
              title="Clear search"
              onMouseDown={(e) => e.preventDefault()}
              onClick={clearSearch}
              className="absolute inset-y-0 right-0 flex w-9 items-center justify-center rounded-r-lg text-[var(--theme-text-muted)] hover:text-[var(--theme-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
            >
              <XMarkIcon className="h-4 w-4" aria-hidden="true" />
            </button>
          )}
        </div>
        <p
          role="status"
          aria-live="polite"
          className="min-h-4 text-xs text-[var(--theme-text-muted)]"
          data-testid="queue-result-count"
        >
          {resultCountText}
        </p>
      </div>
      <span className="sr-only" data-testid="queue-active-count">{activeCount}</span>
    </header>
  )
}

export const QueueControls = memo(QueueControlsInner)
