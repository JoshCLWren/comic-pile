import type { ReactNode } from 'react'
import { CubeIcon } from '@heroicons/react/24/outline'
import type { QueueBrowseFilter, ThreadListItem } from '../../types'
import VirtualizedThreadList, {
  type QueueVirtualizer,
  type UseWindowVirtualizerOptions,
} from './VirtualizedThreadList'

interface QueueSearchMatch {
  id: number
  title: string
  status: 'completed' | 'excluded'
}

interface QueueListProps {
  activeThreads: ThreadListItem[]
  filteredThreads: ThreadListItem[]
  /** Whole-queue active total, including rows outside the loaded result pages. */
  activeCount?: number
  reorderError: string | null
  renderItem: (thread: ThreadListItem, index: number) => ReactNode
  isSearching: boolean
  /** Active issue-level maintenance filter, if any (#6204). */
  browseFilter?: QueueBrowseFilter
  onClearBrowseFilter?: () => void
  /** Active effective-tag filter, if any (#8277). */
  isTagFiltering?: boolean
  onClearTags?: () => void
  sentinelRef: React.Ref<HTMLDivElement>
  hasNextPage: boolean
  isLoading?: boolean
  /** Completed/removed series that match the current search (#4655). */
  completedMatches?: QueueSearchMatch[]
  excludedMatches?: QueueSearchMatch[]
  onOpenCompletedSeries?: (threadId: number) => void
  onRestoreCompletedSeries?: (threadId: number) => void
  onOpenExcludedSeries?: (threadId: number) => void
  /**
   * Injectable window-virtualizer hook forwarded to VirtualizedThreadList.
   * Production leaves this unset; tests substitute a deterministic virtualizer.
   */
  useVirtualizer?: (options: UseWindowVirtualizerOptions) => QueueVirtualizer
}

/**
 * Renders the active queue presentation using the virtualized window-scrolled
 * list for every page. The window owns scrolling so the queue never introduces
 * a nested scroll container. The empty, search-empty, and reorder-error states
 * are owned here so the page only sees a single composed list region.
 */
export function QueueList({
  activeThreads,
  filteredThreads,
  activeCount = activeThreads.length,
  reorderError,
  renderItem,
  isSearching,
  browseFilter = 'all',
  onClearBrowseFilter,
  isTagFiltering = false,
  onClearTags,
  sentinelRef,
  hasNextPage,
  useVirtualizer,
  isLoading = false,
  completedMatches = [],
  excludedMatches = [],
  onOpenCompletedSeries,
  onRestoreCompletedSeries,
  onOpenExcludedSeries,
}: QueueListProps) {
  // My Comics is one column of short, wide rows at every width (#7827), and
  // search/filter results use the same list as the base view (#8214).
  const columns = 1

  // The current filtered page can be empty while its replacement request is
  // still loading. Use the whole-queue total, not the loaded row count, to
  // distinguish that pending state from a settled empty Queue (#3912/#3614).
  if (isSearching && filteredThreads.length === 0 && activeCount > 0 && isLoading) {
    return (
      <div
        role="status"
        className="text-center text-[var(--theme-text-muted)] py-8"
        data-testid="queue-search-loading"
      >
        Loading series...
      </div>
    )
  }

  if (isSearching && filteredThreads.length === 0) {
    const hasOtherMatches = completedMatches.length > 0 || excludedMatches.length > 0
    // The tag selection is the most specific active filter, so its copy leads
    // when it is part of the no-match (#8277).
    const filterCopy = isTagFiltering
      ? 'No active series match the selected tags.'
      : browseFilter === 'unmapped'
        ? 'No active series have comics not matched to ComicVine.'
        : browseFilter === 'missing_cover'
          ? 'No active series have comics missing a cover.'
          : browseFilter === 'upcoming'
            ? 'No active series have upcoming releases.'
            : browseFilter === 'blocked'
              ? 'No active series are blocked.'
              : browseFilter === 'ready'
                ? 'No active series are ready to read.'
                : 'No active series match your search.'
    return (
      <div className="cover-wall-backing text-center text-[var(--theme-text-dim)] space-y-4" data-testid="queue-search-empty">
        <p>{filterCopy}</p>
        {isTagFiltering && onClearTags && (
          <button
            type="button"
            onClick={onClearTags}
            className="action-quiet min-h-11 rounded-lg px-4 text-sm font-bold"
            data-testid="queue-clear-tag-filter"
          >
            Clear tag filters
          </button>
        )}
        {browseFilter !== 'all' && onClearBrowseFilter && (
          <button
            type="button"
            onClick={onClearBrowseFilter}
            className="action-quiet min-h-11 rounded-lg px-4 text-sm font-bold"
          >
            Show all comics
          </button>
        )}
        {hasOtherMatches ? (
          <div className="space-y-3 text-left max-w-xl mx-auto">
            <p className="text-sm text-[var(--theme-text-muted)]">
              {browseFilter === 'all'
                ? 'Found in completed or removed series:'
                : browseFilter === 'unmapped'
                  ? 'Completed or removed series with comics not matched to ComicVine:'
                  : browseFilter === 'missing_cover'
                    ? 'Completed or removed series with comics missing a cover:'
                    : browseFilter === 'upcoming'
                      ? 'Completed or removed series with upcoming releases:'
                      : 'Completed or removed series matching this filter:'}
            </p>
            {completedMatches.map((match) => (
              <div key={`completed-${match.id}`} className="flex items-center justify-between gap-3 rounded-lg border border-[var(--theme-border)] px-3 py-2">
                <div>
                  <p className="text-sm font-semibold text-[var(--theme-text-primary)]">{match.title}</p>
                  <p className="text-xs text-[var(--theme-text-dim)]">Completed</p>
                </div>
                <div className="flex gap-2">
                  <button
                    type="button"
                    className="text-xs font-bold text-[var(--theme-text-muted)] hover:text-[var(--theme-text-primary)] underline"
                    onClick={() => onOpenCompletedSeries?.(match.id)}
                  >
                    Review reads
                  </button>
                  <button
                    type="button"
                    className="text-xs font-bold text-[var(--theme-text-muted)] hover:text-[var(--theme-text-primary)] underline"
                    onClick={() => onRestoreCompletedSeries?.(match.id)}
                  >
                    Restore unread
                  </button>
                </div>
              </div>
            ))}
            {excludedMatches.map((match) => (
              <div key={`excluded-${match.id}`} className="flex items-center justify-between gap-3 rounded-lg border border-[var(--theme-border)] px-3 py-2">
                <div>
                  <p className="text-sm font-semibold text-[var(--theme-text-primary)]">{match.title}</p>
                  <p className="text-xs text-[var(--theme-text-dim)]">Removed</p>
                </div>
                <button
                  type="button"
                  className="text-xs font-bold text-[var(--theme-text-muted)] hover:text-[var(--theme-text-primary)] underline"
                  onClick={() => onOpenExcludedSeries?.(match.id)}
                >
                  Open removed
                </button>
              </div>
            ))}
          </div>
        ) : (
          <p className="text-sm text-[var(--theme-text-muted)]">
            {browseFilter === 'all'
              ? isTagFiltering
                ? 'No completed or removed series match this filter either.'
                : 'No completed or removed series match this search either.'
              : 'No completed or removed series match this filter.'}
          </p>
        )}
      </div>
    )
  }

  if (activeThreads.length === 0) {
    return (
      <div
        className="cover-wall-backing flex flex-col items-center px-4 py-6 text-center"
        data-testid="queue-empty"
      >
        <CubeIcon className="mx-auto h-10 w-10 text-[var(--theme-text-muted)]" aria-hidden="true" />
        <div className="mt-4 space-y-1">
          <p className="text-base font-bold text-[var(--theme-text-primary)]">
            Nothing to roll yet
          </p>
          <p className="text-xs text-[var(--theme-text-dim)]">
            My Comics is empty — add some comic series to get started.
          </p>
        </div>
      </div>
    )
  }

  return (
    <>
      {reorderError && (
        <div
          className="bg-[var(--theme-error)]/10 border border-[var(--theme-error)]/30 text-[var(--theme-error)] px-4 py-3 rounded-xl text-sm font-medium"
          data-testid="queue-reorder-error"
        >
          {reorderError}
        </div>
      )}
      <VirtualizedThreadList
        threads={filteredThreads}
        renderItem={renderItem}
        sentinelRef={sentinelRef}
        hasNextPage={hasNextPage}
        useVirtualizer={useVirtualizer}
        columns={columns}
      />
    </>
  )
}
