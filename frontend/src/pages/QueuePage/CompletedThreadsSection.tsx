import { useState } from 'react'
import LoadingSpinner from '../../components/LoadingSpinner'

interface CompletedThread {
  id: number
  title: string
  notes?: string | null
}

interface CompletedThreadsSectionProps<T extends CompletedThread> {
  threads: T[]
  onReactivate: (thread: T | null) => void
  hasNextPage?: boolean
  isLoadingMore?: boolean
  isError?: boolean
  isLoading?: boolean
  onLoadMore?: () => Promise<void> | void
  onRetry?: () => Promise<void> | void
}

/** Finished series are a separate, cursor-paginated collection from active Queue rows. */
export default function CompletedThreadsSection<T extends CompletedThread>({
  threads,
  onReactivate,
  hasNextPage = false,
  isLoadingMore = false,
  isError = false,
  isLoading = false,
  onLoadMore,
  onRetry,
}: CompletedThreadsSectionProps<T>) {
  const [isExpanded, setIsExpanded] = useState(false)

  if (threads.length === 0 && !isError) {
    // An empty settled shelf means "no finished series"; an empty in-flight
    // shelf means "the first page has not landed yet" and must not render as
    // nothing (the original #5171 disappearance, now guarded at the source).
    if (isLoading) {
      return (
        <section className="space-y-4" aria-labelledby="finished-series-heading">
          <h2
            id="finished-series-heading"
            className="text-lg md:text-xl font-black text-[var(--theme-text-primary)]"
          >
            Finished Series
          </h2>
          <div
            className="flex items-center justify-center px-2 py-8"
            data-testid="completed-threads-loading"
          >
            <LoadingSpinner message="Loading finished series..." />
          </div>
        </section>
      )
    }
    return null
  }

  const handleReactivate = (thread: T | null) => {
    setIsExpanded(false)
    onReactivate(thread)
  }
  // The Rust collection returns a continuation cursor, not a total count.
  const loadedCount = `${threads.length}${hasNextPage ? '+' : ''}`

  return (
    <section className="space-y-4" aria-labelledby="finished-series-heading">
      <header className="flex flex-wrap items-start justify-between gap-3 px-2">
        <div className="min-w-0">
          <h2
            id="finished-series-heading"
            className="text-lg md:text-xl font-black text-[var(--theme-text-primary)]"
          >
            Finished Series
          </h2>
          <p className="text-xs text-[var(--theme-text-dim)]">
            {threads.length} finished series loaded{hasNextPage ? ', more available' : ''}
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          {threads.length > 0 && (
            <>
              <button
                type="button"
                onClick={() => handleReactivate(null)}
                className="action-quiet action-quiet-emphasis min-h-10 max-w-full px-3 md:px-4 py-2 rounded-xl text-sm font-bold text-center"
              >
                Add back to My Comics
              </button>
              <button
                type="button"
                onClick={() => setIsExpanded((expanded) => !expanded)}
                aria-expanded={isExpanded}
                aria-controls="completed-thread-list"
                className="action-quiet min-h-10 max-w-full px-3 md:px-4 py-2 rounded-xl text-sm font-bold text-center"
              >
                {isExpanded ? 'Hide Finished' : `Show Finished (${loadedCount})`}
              </button>
            </>
          )}
        </div>
      </header>

      {isError && (
        <div role="alert" className="text-sm text-[var(--theme-error)] px-2">
          Couldn&apos;t load finished series.
          {onRetry && (
            <button
              type="button"
              className="ml-2 underline"
              onClick={() => { void onRetry() }}
            >
              Try again
            </button>
          )}
        </div>
      )}

      <div id="completed-thread-list" className="space-y-4" hidden={!isExpanded}>
        <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-4">
          {threads.map((thread) => (
            <div key={thread.id} className="surface-panel p-4 space-y-2">
              <div className="flex items-center justify-between gap-3">
                <div className="min-w-0">
                  <p className="text-sm font-black text-[var(--theme-text-primary)] truncate">{thread.title}</p>
                </div>
                <button
                  type="button"
                  onClick={() => handleReactivate(thread)}
                  aria-label={`Add ${thread.title} back to My Comics`}
                  className="action-quiet px-3 py-1.5 rounded-lg text-xs font-bold"
                >
                  Add back to My Comics
                </button>
              </div>
              {thread.notes && <p className="text-xs text-[var(--theme-text-dim)]">{thread.notes}</p>}
            </div>
          ))}
        </div>
        {hasNextPage && onLoadMore && (
          <button
            type="button"
            disabled={isLoadingMore}
            onClick={() => { void onLoadMore() }}
            className="action-quiet mx-auto block rounded-lg px-4 py-2 text-sm font-semibold disabled:opacity-50"
          >
            {isLoadingMore ? 'Loading more finished series...' : 'Load more finished series'}
          </button>
        )}
      </div>
    </section>
  )
}
