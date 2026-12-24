import { Link } from 'react-router-dom'
import { useEffect, useMemo, useState, useCallback } from 'react'
import { useActivity } from '../hooks/useActivity'
import { useDebounce } from '../hooks/useDebounce'
import { useIssueCards, indexIssueCards } from '../hooks/useIssueCards'
import ActivityTimeline, { canonicalActivityIssueId } from './history/ActivityTimeline'
import HistoryFilters, { HistorySecondaryButton } from './HistoryFilters'
import {
  EMPTY_ACTIVITY_FILTERS,
  hasActiveActivityFilters,
  isInvertedDateRange,
  normalizeActivityFilters,
  type ActivityFilters,
} from '../utils/activityFilters'
import { issuesApi } from '../services/api-issues'
import { queryClient } from '../query/queryClient'
import { invalidateAfterRecoveryUndo } from '../query/recoveryCacheEffects'
import { useBulkReadOperations } from '../hooks/useBulkReadOperations'
import { collectAllPages, MAX_ISSUE_COLLECTION_PAGES } from '../pagination/collectAllPages'

const FILTER_DEBOUNCE_MS = 400

export default function HistoryPage() {
  // Only the two text inputs are debounced so typing does not issue a request
  // per keystroke; type/date selects apply immediately. An emptied draft
  // bypasses the debounce so Clear and backspacing never send a half-cleared
  // request with stale text. The applied filters feed both the query key and
  // the server request, so chronology and pagination stay resource-owned.
  const [filterDraft, setFilterDraft] = useState<ActivityFilters>(EMPTY_ACTIVITY_FILTERS)
  const debouncedQuery = useDebounce(filterDraft.q, FILTER_DEBOUNCE_MS)
  const debouncedSeries = useDebounce(filterDraft.series, FILTER_DEBOUNCE_MS)
  const requestedFilters = useMemo(
    () =>
      normalizeActivityFilters({
        ...filterDraft,
        q: filterDraft.q === '' ? '' : debouncedQuery,
        series: filterDraft.series === '' ? '' : debouncedSeries,
      }),
    [filterDraft, debouncedQuery, debouncedSeries],
  )
  // A typed From > To range is never sent: keep the last valid applied filters
  // so the page shows real results and an inline error instead of an
  // unrecoverable 400 with a Retry button that can never succeed.
  const [lastValidFilters, setLastValidFilters] = useState<ActivityFilters>(EMPTY_ACTIVITY_FILTERS)
  useEffect(() => {
    if (!isInvertedDateRange(requestedFilters)) setLastValidFilters(requestedFilters)
  }, [requestedFilters])
  const filters = isInvertedDateRange(requestedFilters) ? lastValidFilters : requestedFilters
  const hasFilters = hasActiveActivityFilters(filters)
  const clearFilters = useCallback(() => setFilterDraft(EMPTY_ACTIVITY_FILTERS), [])
  const {
    data: activity,
    isPending,
    isLoadingMore,
    hasMore,
    loadMore,
    error,
    isRetrying,
    refetch,
  } = useActivity(filters)
  const [restoringThreadId, setRestoringThreadId] = useState<number | null>(null)
  const [restoreMessage, setRestoreMessage] = useState<string | null>(null)
  const {
    operations: bulkReadOperations,
    message: bulkUndoMessage,
    undo: undoBulkRead,
  } = useBulkReadOperations(issuesApi)
  // One bounded batch projection for the visible page of exact owned issues;
  // never one request per rendered row. It feeds the timeline's covered rows.
  const visibleIssueIds = useMemo(
    () => (activity ?? [])
      .map((item) => canonicalActivityIssueId(item.issue_id))
      .filter((id): id is number => id != null),
    [activity],
  )
  const cardsQuery = useIssueCards(visibleIssueIds)
  const cardsByIssue = useMemo(() => indexIssueCards(cardsQuery.data), [cardsQuery.data])

  // Controls stay mounted across loading, failure and empty states so a reader
  // can change or clear a filter without waiting for the current request.
  const pageHeader = (
    <header className="cover-wall-backing flex flex-wrap items-end justify-between gap-3 px-2">
      <div>
        <h1 className="text-2xl md:text-4xl font-black text-[var(--theme-text-primary)]">History</h1>
        <p className="mt-2 text-base font-semibold text-[var(--theme-text-dim)]">Your reading activity</p>
        <Link
          to="/reader-stats"
          className="mt-2 inline-block text-sm font-semibold text-[var(--theme-continuity-accent)] underline decoration-dotted underline-offset-2"
        >
          View Reading Stats
        </Link>
        {restoreMessage && <p className="mt-2 text-sm text-[var(--theme-text-muted)]">{restoreMessage}</p>}
        {bulkUndoMessage && (
          <p className="mt-2 text-sm text-[var(--theme-text-muted)]" role="status">{bulkUndoMessage}</p>
        )}
      </div>
    </header>
  )
  const filterPanel = (
    <div className="px-2">
      <HistoryFilters filters={filterDraft} onChange={setFilterDraft} onClear={clearFilters} />
    </div>
  )
  // A polite live region announces filter results without taking over the
  // single `role="status"` used by the page's in-flow status messages.
  const statusAnnouncement = (message: string) => (
    <p className="sr-only" aria-live="polite">
      {message}
    </p>
  )

  const handleRestoreUnread = useCallback(async (threadId: number) => {
    setRestoringThreadId(threadId)
    setRestoreMessage(null)
    try {
      const collected = await collectAllPages({
        fetchPage: (token) => issuesApi.list(threadId, {
          status: 'read', page_size: 100, page_token: token ?? undefined,
        }),
        selectItems: (page) => page.issues.map((issue) => issue.id),
        selectNextToken: (page) => page.next_page_token || null,
        maxPages: MAX_ISSUE_COLLECTION_PAGES,
      })
      if (collected.stopReason === 'max-pages') {
        throw new Error('Unable to load every read issue for this series.')
      }
      const ids = collected.items
      if (ids.length === 0) {
        setRestoreMessage('No read issues to restore.')
        return
      }
      await issuesApi.bulkMarkUnread(ids)
      // Restoring read issues is an undo of committed progress; one shared
      // pass reconciles Queue, Roll, History and list readers (#6159).
      await invalidateAfterRecoveryUndo(queryClient)
      setRestoreMessage('Restored read issues to unread.')
    } catch {
      setRestoreMessage('Failed to restore unread issues.')
    } finally {
      setRestoringThreadId(null)
    }
  }, [])

  if (isPending) {
    // A timed-out first page stays pending through the shared retry policy
    // (issue #3429). Once an attempt has failed, say so and offer recovery
    // instead of holding a bare spinner until retries exhaust. isRetrying stays
    // true across a user-initiated retry, so pressing Retry never drops the user
    // back onto the bare splash.
    if (isRetrying) {
      return (
        <div className="space-y-6 md:space-y-8 pb-20">
          {pageHeader}
          {filterPanel}
          {statusAnnouncement('Still loading your history')}
          <div className="cover-wall-backing mx-auto flex w-fit flex-col items-center justify-center gap-4 p-6">
            <p role="status" className="text-sm font-bold text-[var(--theme-text-muted)]">
              Still loading your history… your library is safe.
            </p>
            <HistorySecondaryButton onClick={() => void refetch()}>
              Retry
            </HistorySecondaryButton>
          </div>
        </div>
      )
    }
    return (
      <div className="space-y-6 md:space-y-8 pb-20">
        {pageHeader}
        {filterPanel}
        {statusAnnouncement('Loading activity')}
        <div className="flex items-center justify-center py-20">Loading...</div>
      </div>
    )
  }

  if (error && !isLoadingMore && (!activity || activity.length === 0)) {
    return (
      <div className="space-y-6 md:space-y-8 pb-20">
        {pageHeader}
        {filterPanel}
        {statusAnnouncement('Activity failed to load')}
        <div className="flex flex-col items-center justify-center gap-4 py-20">
          <p role="alert" className="error-message">
            Failed to load activity
          </p>
          <HistorySecondaryButton onClick={() => void refetch()}>
            Retry
          </HistorySecondaryButton>
        </div>
      </div>
    )
  }

  if (!activity || activity.length === 0) {
    return (
      <div className="space-y-6 md:space-y-8 pb-20">
        {pageHeader}
        {filterPanel}
        {statusAnnouncement(
          hasFilters ? 'No results for the selected filters' : 'Activity history is empty',
        )}
        <div className="cover-wall-backing text-center text-[var(--theme-text-dim)]" role="status">
          {hasFilters ? 'No activity matches these filters' : 'No activity yet'}
        </div>
      </div>
    )
  }

  return (
    <div className="space-y-6 md:space-y-8 pb-20">
      {pageHeader}
      {filterPanel}
      {statusAnnouncement(
        `Showing ${activity.length} ${activity.length === 1 ? 'activity' : 'activities'}`,
      )}

      {bulkReadOperations.length > 0 && (
        <section
          className="surface-panel p-3 md:p-4 space-y-2"
          data-testid="bulk-read-operations"
          aria-label="Reviewable bulk reads"
        >
          <h2 className="text-base font-bold text-[var(--theme-text-primary)]">
            Reviewable bulk reads
          </h2>
          <ul className="divide-y divide-[var(--theme-border)]">
            {bulkReadOperations.map(({ threadId, operation }) => (
              <li key={operation.id} className="flex flex-wrap items-center justify-between gap-3 py-2">
                <span className="text-xs text-[var(--theme-text-muted)]">
                  Operation #{operation.id} · {operation.items.length} issue
                  {operation.items.length === 1 ? '' : 's'} · series {threadId}
                </span>
                <button
                  type="button"
                  className="inline-flex min-h-11 items-center text-sm font-medium text-[var(--theme-text-primary)] underline disabled:opacity-50"
                  onClick={() => void undoBulkRead(threadId, operation.id)}
                >
                  Undo
                </button>
              </li>
            ))}
          </ul>
        </section>
      )}

      <ActivityTimeline
        activity={activity}
        cardsByIssue={cardsByIssue}
        restoringThreadId={restoringThreadId}
        onRestoreUnread={(threadId) => void handleRestoreUnread(threadId)}
      />

      {isLoadingMore && (
        <div className="flex items-center justify-center py-8" role="status" aria-live="polite">
          <div className="cover-wall-backing px-3 py-1 text-sm font-bold text-[var(--theme-text-muted)]">
            Loading more...
          </div>
        </div>
      )}

      {error && !isLoadingMore && (
        <div className="cover-wall-backing mx-auto w-fit px-4 py-4 text-center">
          <p className="text-sm font-bold text-[var(--theme-error)] mb-3">
            Failed to load more activity
          </p>
          <HistorySecondaryButton onClick={loadMore}>
            Retry
          </HistorySecondaryButton>
        </div>
      )}

      {hasMore && !isLoadingMore && (
        <div className="flex justify-center pt-4 pb-8">
          <HistorySecondaryButton onClick={loadMore} className="h-10 px-6 md:h-12 md:px-8">
            Load more activity
          </HistorySecondaryButton>
        </div>
      )}
    </div>
  )
}
