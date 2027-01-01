import { useCallback, useContext } from 'react'
import { AuthContext } from '../../contexts/AuthContext'
import { useRollNudge } from './useRollNudge'
import { useQueueCompletedSearch } from './useQueueCompletedSearch'
import LoadingSpinner from '../../components/LoadingSpinner'
import { useInfiniteScroll } from '../../hooks/useInfiniteScroll'
import QueueBulkReadOperations from './QueueBulkReadOperations'
import { useCreateThread, useReactivateThread, useUpdateThread } from '../../hooks/useThread'
import { useMoveToPosition, useQueueThreads } from '../../hooks/useQueue'
import { useCompletedThreads } from '../../hooks/useCompletedThreads'
import { readRollSnoozes } from '../../services/api-roll'
import { useRollPendingSync } from './useRollPendingSync'
import { invalidateAfterIssueEdit, invalidateAfterQueueMutation } from '../../query/cacheEffects'
import { queryClient } from '../../query/queryClient'
import { PositionMenuProvider } from '../../contexts/PositionMenuProvider'
import type { ThreadListItem, ThreadCreatePayload, ThreadPatchPayload } from '../../types'
import CompletedThreadsSection from './CompletedThreadsSection'
import ExcludedThreadsSection from './ExcludedThreadsSection'
import { QueueControls } from './QueueControls'
import { QueueList } from './QueueList'
import { QueueBoundaryNotice } from './QueueBoundaryNotice'
import { ReadingGraphProblemCard } from '../../components/ReadingGraphProblemCard'
import { QueueModals } from './QueueModals'
import QueueBulkMapSeriesDialog from '../../components/QueueBulkMapSeriesDialog'
import { QueueConfirmDialogs } from './QueueConfirmDialogs'
import { useQueueBulkMapping } from './useQueueBulkMapping'
import { useQueueBrowseState } from './useQueueBrowseState'
import { useQueueFilters } from './useQueueFilters'
import { useQueueListLoading } from './useQueueListLoading'
import { useQueueRestore } from './useQueueRestore'
import { useQueueThreadActions } from './useQueueThreadActions'
import { useQueueThreadCards } from './useQueueThreadCards'
import { useQueueIssueSheet } from './useQueueIssueSheet'
import QueueIssueSheet from './QueueIssueSheet'
import { useQueueModals as useQueueModalsHook } from './useQueueModals'
import { useQueueReposition } from './useQueueReposition'
import { useRemovedShelf } from './useRemovedShelf'
import LibrarySearchPanel from '../../components/LibrarySearchPanel'
import DataSourceCredit, { comicVineSource } from '../../components/DataSourceCredit'

/**
 * Route entry for the Queue page. The component composes the focused
 * retained feature modules (`QueueControls`, `QueueList`, `QueueModals`,
 * `CompletedThreadsSection`, `ExcludedThreadsSection`, and the row renderer
 * `useQueueThreadCards`) plus the page-level navigation/error boundary
 * concerns. Data ownership stays in the page so a second cache layer is
 * never introduced.
 */
export default function QueuePage() {
  // The tag selection is stored under the signed-in reader's own key (#8277);
  // a degraded pre-auth mount keeps the sessionless bucket until auth settles.
  const auth = useContext(AuthContext)
  const browse = useQueueBrowseState(auth?.user?.id ?? null)
  const {
    sortBy,
    searchQuery,
    browseFilter,
    tagIds,
    tagLimitMessage,
    isSearching,
    isFiltering,
    isTagFiltering,
  } = browse

  const queueLoader = useQueueThreads(searchQuery, sortBy, undefined, browseFilter, tagIds)
  const {
    data: threads,
    isPending,
    isError,
    nextPageToken,
    loadMore,
    activeCount,
    excludedCount,
    resultCountText,
  } = queueLoader

  // Series that show the per-row `Map series` repair action are the bulk scope.
  const bulkMapping = useQueueBulkMapping(queueLoader)
  const createMutation = useCreateThread()
  const updateMutation = useUpdateThread()
  const reactivateMutation = useReactivateThread()
  const moveToPositionMutation = useMoveToPosition()
  // Finished/removed shelves are separate bounded reads (#5171) rendered below
  // the active list: read them only once it is exhausted or a search needs them (#7620).
  const queueSettled = threads !== null || isError
  const shelvesEnabled = queueSettled && (!nextPageToken || isSearching || isFiltering)
  const completed = useCompletedThreads(shelvesEnabled)
  // The removed shelf stays unread on open (#7620) and loads on the first
  // header tap, which opens the list and scrolls to it (#7726).
  const { excludedThreads, removedRequested, removedExpanded, setRemovedExpanded, openRemoved } = useRemovedShelf()
  const { handleRestore, handleRestoreGroup, restoreError, isRestoring } = useQueueRestore()

  const restoreRemoved = useCallback((id: number) => {
    void handleRestore(id, excludedThreads.find((thread) => thread.id === id)?.title)
  }, [excludedThreads, handleRestore])

  const { activeThreads, filteredThreads } = useQueueFilters(threads, sortBy, searchQuery)
  const authoritativeActiveCount = activeCount ?? activeThreads.length
  // True while the Queue list is still fetching, told apart from a settled zero-match (#3912).
  const queueListLoading = useQueueListLoading()

  // Completed/excluded rows carry maintenance counts and honor the issue filter,
  // sharing the page's shelf gate so a deferred read is never re-enabled (#6204/#7620).
  const completedSearch = useQueueCompletedSearch(
    searchQuery, browseFilter, shelvesEnabled, removedRequested ? excludedThreads : undefined,
  )

  const submitCreate = useCallback(
    (input: ThreadCreatePayload) =>
      // SAFETY: useCreateThread exposes mutateAsync, so this resolves to the created thread record
      createMutation.mutate(input) as Promise<{ id?: number }>,
    [createMutation],
  )
  const submitEdit = useCallback(
    (input: { id: number; data: ThreadPatchPayload }) => updateMutation.mutate(input),
    [updateMutation],
  )
  const submitReactivate = useCallback(
    (input: { thread_id: number; issues_to_add: number }) => reactivateMutation.mutate(input),
    [reactivateMutation],
  )

  const rollNudge = useRollNudge()
  const rollPendingSync = useRollPendingSync({ snoozedThreadIds: readRollSnoozes(), refetchQueue: queueLoader.refetch })
  // Row actions write the same browser-owned pending partition this page reads (#6494).
  const actions = useQueueThreadActions({ userId: rollPendingSync.pendingUserId })
  const modals = useQueueModalsHook({
    threads,
    onCreated: rollNudge.onCreated,
    // Refetch so a confirmed edit (e.g. a completed series) reconciles the Queue now (#4181).
    onUpdated: rollPendingSync.onUpdated,
    onReactivated: async () => {},
    refetchRollState: rollPendingSync.onRefetchRollState,
    submitCreate,
    submitEdit,
    submitReactivate,
    isPendingCreate: createMutation.isPending,
    isPendingEdit: updateMutation.isPending,
    showRollNudge: rollNudge.showRollNudge,
    onDismissRollNudge: rollNudge.onDismissRollNudge,
    onRollNudgeNavigate: rollNudge.onRollNudgeNavigate,
  })

  const handleIssueChanged = useCallback(() => {
    if (modals.editingThread) void invalidateAfterIssueEdit(queryClient, modals.editingThread.id)
  }, [modals.editingThread])

  // The phone exact-issue sheet is page-owned so it survives its row leaving
  // the active filter after a cover repair (#6666).
  const issueSheet = useQueueIssueSheet()

  // Row rendering (blocking, crossovers, snooze state, recovery links) lives in the extracted module.
  const { renderThreadCard, boundaryError, retryBoundaries } = useQueueThreadCards({
    actions,
    activeThreads,
    activeQueueCount: authoritativeActiveCount,
    modals,
    rollState: rollPendingSync.rollState,
    sortBy,
    onOpenIssueSheet: issueSheet.openIssueSheet,
  })

  const { handleRepositionConfirm } = useQueueReposition({
    repositioningThread: modals.repositioningThread,
    closeRepositionModal: modals.closeRepositionModal,
    queueSize: authoritativeActiveCount,
    moveToPosition: moveToPositionMutation.mutate,
  })

  const handleLoadMore = useCallback(() => void loadMore().catch(() => undefined), [loadMore])

  const { sentinelRef } = useInfiniteScroll({
    onLoadMore: handleLoadMore,
    hasMore: !!nextPageToken,
    isLoading: isPending,
  })

  const mobileAddEnabled = !modals.isAnyModalOpen
  const shuffleDisabled = authoritativeActiveCount < 2

  if (isPending && !threads?.length) {
    return <LoadingSpinner fullScreen />
  }
  return (
    <PositionMenuProvider>
      <div className="space-y-6 md:space-y-10 pb-[calc(10rem_+_env(safe-area-inset-bottom))] md:pb-10">
        <QueueControls
          activeCount={authoritativeActiveCount}
          resultCountText={resultCountText}
          shuffleDisabled={shuffleDisabled}
          shufflePending={actions.isShufflePending}
          onShuffle={actions.requestShuffle}
          onAddSeries={modals.showAddSeriesComicVineModal}
          onBulkMapSeries={bulkMapping.openBulkMap}
          bulkMapDisabled={bulkMapping.bulkMapDisabled}
          sortBy={sortBy}
          onSortChange={browse.setSortBy}
          browseFilter={browseFilter}
          onBrowseFilterChange={browse.setBrowseFilter}
          tagIds={tagIds}
          tagLimitMessage={tagLimitMessage}
          onToggleTag={browse.toggleTag}
          onClearTags={browse.clearTags}
          searchQuery={searchQuery}
          onSearchChange={browse.setSearchQuery}
          removedCount={excludedCount ?? 0}
          onOpenRemoved={openRemoved}
        />
        <LibrarySearchPanel initialScope="queue" />
        <QueueBulkReadOperations />
        {mobileAddEnabled && (
          <button
            type="button"
            onClick={modals.showAddSeriesComicVineModal}
            className="md:hidden fixed bottom-[calc(6rem_+_env(safe-area-inset-bottom))] right-4 h-14 w-14 rounded-full bg-[var(--theme-primary-action)] text-[var(--theme-primary-action-text)] font-black text-3xl shadow-[0_4px_20px_color-mix(in_srgb,var(--theme-primary-action)_40%,transparent)] z-50 flex items-center justify-center hover:bg-[var(--theme-primary-action-hover)] transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] focus-visible:ring-offset-2 focus-visible:ring-offset-[var(--theme-bg-page)]"
            aria-label="Add series"
          >
            +
          </button>
        )}

        <QueueBoundaryNotice isError={boundaryError} onRetry={retryBoundaries} />
        <ReadingGraphProblemCard />

        <QueueList
          activeThreads={activeThreads}
          filteredThreads={
            (isSearching || isFiltering || isTagFiltering) && queueLoader.isPlaceholderData
              ? []
              : filteredThreads
          }
          activeCount={authoritativeActiveCount}
          reorderError={actions.reorderError}
          renderItem={renderThreadCard}
          isSearching={isSearching || isFiltering || isTagFiltering}
          browseFilter={browseFilter}
          isTagFiltering={isTagFiltering}
          onClearBrowseFilter={() => browse.setBrowseFilter('all')}
          onClearTags={browse.clearTags}
          sentinelRef={sentinelRef}
          hasNextPage={!!nextPageToken}
          isLoading={queueListLoading}
          completedMatches={completedSearch.completedMatches}
          excludedMatches={completedSearch.excludedMatches}
          onOpenCompletedSeries={completedSearch.openCompletedSeries}
          onRestoreCompletedSeries={(id) => { void completedSearch.handleRestoreCompletedSeries(id) }}
          onOpenExcludedSeries={completedSearch.openExcludedSeries}
        />

        <CompletedThreadsSection
          threads={completed.threads}
          hasNextPage={completed.hasNextPage}
          isLoadingMore={completed.isLoadingMore}
          isError={completed.isError}
          isLoading={completed.isLoading}
          onLoadMore={completed.loadMore}
          onRetry={completed.retry}
          onReactivate={modals.openReactivateModal}
        />

        <ExcludedThreadsSection
          threads={excludedThreads}
          isRestoring={isRestoring}
          error={restoreError}
          onRestore={restoreRemoved}
          onRestoreGroup={handleRestoreGroup}
          expanded={removedExpanded}
          onExpandedChange={setRemovedExpanded}
        />

        {isError && threads !== null && (
          <div role="alert" className="text-sm text-[var(--theme-error)] text-center px-2 space-y-2">
            <p>Couldn&apos;t load the next batch of series.</p>
            {nextPageToken && (
              <button
                type="button"
                onClick={handleLoadMore}
                className="mx-auto block rounded-md bg-[var(--theme-primary-action)] px-3 py-1.5 text-sm font-semibold text-[var(--theme-primary-action-text)] hover:bg-[var(--theme-primary-action)] transition-colors"
                data-testid="queue-load-more-retry"
              >
                Try again
              </button>
            )}
          </div>
        )}

        {isPending && threads !== null && threads.length > 0 && (
          <div className="px-2 flex justify-center py-4" data-testid="queue-loading-more">
            <LoadingSpinner />
          </div>
        )}

        <QueueModals
          openModal={modals.openModal}
          createForm={modals.createForm}
          editForm={modals.editForm}
          createError={modals.createError}
          editError={modals.editError}
          setCreateForm={modals.setCreateForm}
          setEditForm={modals.setEditForm}
          issuePreview={modals.issuePreview}
          issueParseError={modals.issueParseError}
          issueParseWarnings={modals.issueParseWarnings}
          issueParseBreakdown={modals.issueParseBreakdown}
          editingThread={modals.editingThread}
          repositioningThread={modals.repositioningThread}
          dependencyThread={modals.dependencyThread}
          threadToMigrate={modals.threadToMigrate}
          showMigrationDialog={modals.showMigrationDialog}
          reactivateThreadId={modals.reactivateThreadId}
          setReactivateThreadId={modals.setReactivateThreadId}
          issuesToAdd={modals.issuesToAdd}
          setIssuesToAdd={modals.setIssuesToAdd}
          activeThreads={activeThreads}
          completedThreads={completed.threads}
          queueSize={authoritativeActiveCount}
          onCreateSubmit={modals.handleCreateSubmit}
          onEditSubmit={modals.handleEditSubmit}
          onEditUndoAvailable={modals.setEditUndoAvailable}
          onReactivateSubmit={modals.handleReactivateSubmit}
          onRepositionConfirm={handleRepositionConfirm}
          onDependencyChanged={() => invalidateAfterQueueMutation(queryClient)}
          onCloseCreate={modals.closeCreateModal}
          onCloseEdit={modals.closeEditModal}
          onCloseReactivate={modals.closeReactivateModal}
          onCloseReposition={modals.closeRepositionModal}
          onCloseDependency={modals.closeDependenciesModal}
          onMigrationComplete={modals.handleMigrationComplete}
          onMigrationSkip={modals.handleMigrationSkip}
          onCloseMigration={modals.closeMigrationDialog}
          onOpenMigrationDialog={modals.openMigrationDialog}
          onOpenDependencies={modals.editingThread ? () => modals.openDependenciesModal(modals.editingThread!) : undefined}
          onIssueChanged={handleIssueChanged}
          onIssuesLoaded={modals.markIssuesLoaded}
          isPendingCreate={modals.isPendingCreate}
          isPendingEdit={modals.isPendingEdit}
          isPendingReactivate={reactivateMutation.isPending}
          isIssuesLoading={modals.isIssuesLoading}
          showRollNudge={modals.showRollNudge}
          onDismissRollNudge={modals.dismissRollNudge}
          onRollNudgeNavigate={modals.rollNudgeNavigate}
          onCloseAddSeriesComicVine={modals.closeAddSeriesComicVineModal}
          onTypeInSeries={modals.showCreateModal}
        />

        <QueueConfirmDialogs
          actions={actions}
          seriesCount={authoritativeActiveCount}
          shufflePending={actions.isShufflePending}
        />
        <QueueBulkMapSeriesDialog {...bulkMapping.dialogProps} />

        {issueSheet.sheet && (
          <QueueIssueSheet
            isOpen
            threadId={issueSheet.sheet.threadId}
            threadTitle={issueSheet.sheet.threadTitle}
            issuesRemaining={issueSheet.sheet.issuesRemaining}
            onMigrate={issueSheet.sheet.onMigrate}
            onClose={issueSheet.closeIssueSheet}
            returnFocusRef={issueSheet.returnFocusRef}
          />
        )}
        <DataSourceCredit className="mt-6 px-1" sources={[comicVineSource()]} />
      </div>
    </PositionMenuProvider>
  )
}
