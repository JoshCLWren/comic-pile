import { useCallback, useContext } from 'react'
import { useRollNudge } from './useRollNudge'
import { useQueueCompletedSearch } from './useQueueCompletedSearch'
import LoadingSpinner from '../../components/LoadingSpinner'
import { useInfiniteScroll } from '../../hooks/useInfiniteScroll'
import QueueBulkReadOperations from './QueueBulkReadOperations'
import { useCreateThread, useReactivateThread, useUpdateThread } from '../../hooks/useThread'
import { useExcludedThreads, useMoveToPosition, useQueueThreads, useShuffleQueue } from '../../hooks/useQueue'
import { useCompletedThreads } from '../../hooks/useCompletedThreads'
import { useRollBootstrap } from '../../hooks/useRollBootstrap'
import { useRollPendingSync } from './useRollPendingSync'
import { useRollPendingSelectionController } from '../../state/rollPendingSelection'
import { useToast } from '../../contexts/useToast'
import { invalidateAfterIssueEdit, invalidateAfterQueueMutation } from '../../query/cacheEffects'
import { queryClient } from '../../query/queryClient'
import { PositionMenuProvider } from '../../contexts/PositionMenuProvider'
import { AuthContext } from '../../contexts/AuthContext'
import type { ThreadListItem, ThreadCreatePayload, ThreadPatchPayload } from '../../types'
import CompletedThreadsSection from './CompletedThreadsSection'
import ExcludedThreadsSection from './ExcludedThreadsSection'
import { QueueControls } from './QueueControls'
import { QueueList } from './QueueList'
import { QueueBoundaryNotice } from './QueueBoundaryNotice'
import { ReadingGraphProblemCard } from '../../components/ReadingGraphProblemCard'
import { QueueModals } from './QueueModals'
import DeleteThreadDialog from './DeleteThreadDialog'
import RemoveThreadDialog from './RemoveThreadDialog'
import ShuffleQueueDialog from './ShuffleQueueDialog'
import QueueBulkMapSeriesDialog from '../../components/QueueBulkMapSeriesDialog'
import { useQueueBulkMapping } from './useQueueBulkMapping'
import { useQueueBrowseState } from './useQueueBrowseState'
import { useQueueFilters } from './useQueueFilters'
import { useQueueListLoading } from './useQueueListLoading'
import { useQueueRestore } from './useQueueRestore'
import { useQueueThreadActions } from './useQueueThreadActions'
import { useQueueThreadCards } from './useQueueThreadCards'
import { useQueueModals as useQueueModalsHook } from './useQueueModals'
import LibrarySearchPanel from '../../components/LibrarySearchPanel'

/**
 * Route entry for the Queue page. The component composes the focused
 * retained feature modules (`QueueControls`, `QueueList`, `QueueModals`,
 * `CompletedThreadsSection`, `ExcludedThreadsSection`, and the row renderer
 * `useQueueThreadCards`) plus the page-level navigation/error boundary
 * concerns. Data ownership stays in the page so a second cache layer is
 * never introduced.
 */
export default function QueuePage() {
  const { showToast } = useToast()
  const browse = useQueueBrowseState()
  const { sortBy, searchQuery, browseFilter, isSearching, isFiltering } = browse

  const queueLoader = useQueueThreads(searchQuery, sortBy, undefined, browseFilter)
  const {
    data: threads,
    isPending,
    isError,
    nextPageToken,
    loadMore,
    activeCount,
    resultCountText,
  } = queueLoader

  // Series that show the per-row `Map series` repair action are the bulk scope.
  const bulkMapping = useQueueBulkMapping(queueLoader)
  const { data: rollBootstrap } = useRollBootstrap()
  const createMutation = useCreateThread()
  const updateMutation = useUpdateThread()
  const reactivateMutation = useReactivateThread()
  const moveToPositionMutation = useMoveToPosition()
  const shuffleQueueMutation = useShuffleQueue()
  // Completed and excluded series have their own bounded, cursor-owned reads.
  // The active Queue endpoint cannot return finished rows (#5171).
  const completed = useCompletedThreads()
  const { threads: excludedThreads } = useExcludedThreads(true)
  const { handleRestore, handleRestoreGroup, restoreError, isRestoring } = useQueueRestore()

  const { activeThreads, filteredThreads } = useQueueFilters(threads, sortBy, searchQuery)
  const authoritativeActiveCount = activeCount ?? activeThreads.length
  // True while the Queue list is still fetching, told apart from a settled zero-match (#3912).
  const queueListLoading = useQueueListLoading()

  // Completed/excluded rows carry maintenance counts and honor the issue filter (#6204).
  const completedSearch = useQueueCompletedSearch(searchQuery, browseFilter)

  // Browser-owned pending selection (#6493/#6494): partitioned by the signed-in
  // user's id (auth identity first, Bootstrap's user id while auth settles),
  // so Queue and Roll share the same pending issue across tabs.
  const auth = useContext(AuthContext)
  const pendingUserId = auth?.user?.id ?? rollBootstrap?.user_id ?? null
  const pendingSelection = useRollPendingSelectionController(pendingUserId)
  const rollPendingSync = useRollPendingSync({
    rollBootstrap,
    userId: pendingUserId,
    refetchQueue: queueLoader.refetch,
  })

  const actions = useQueueThreadActions({}, { pendingSelection })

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
  // Browser-owned pending selection (#6493/#6494): partitioned by the signed-in
  // user's id (auth identity first, Bootstrap's user id while auth settles),
  // so Queue and Roll share the same pending issue across tabs.
  const auth = useContext(AuthContext)
  const pendingUserId = auth?.user?.id ?? rollBootstrap?.user_id ?? null
  const pendingSelection = useRollPendingSelectionController(pendingUserId)
  const rollPendingSync = useRollPendingSync({
    rollBootstrap,
    userId: pendingUserId,
    refetchQueue: queueLoader.refetch,
  })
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

  // Row rendering (blocking, crossovers, snooze state, recovery links) lives in the extracted module.
  const { renderThreadCard, boundaryError, retryBoundaries } = useQueueThreadCards({
    actions,
    activeThreads,
    modals,
    rollState: rollPendingSync.rollState,
    pendingThreadId: pendingSelection.selection?.threadId ?? null,
    // Rating the pending issue from Queue clears the browser-owned selection
    // so it disappears from Roll as well (#6493/#6494).
    onIssueSaved: (issueId) => pendingSelection.clearForIssue(issueId),
    sortBy,
  })

  const handleRepositionConfirm = useCallback(
    async (targetPosition: number) => {
      if (!modals.repositioningThread) return
      if (targetPosition < 1 || targetPosition > authoritativeActiveCount) {
        showToast('Invalid position specified. Please choose a valid position.', 'error')
        return
      }
      try {
        await moveToPositionMutation.mutate({
          id: modals.repositioningThread.id,
          position: targetPosition,
        })
        modals.closeRepositionModal()
      } catch {
        modals.closeRepositionModal()
        showToast('Failed to reposition thread. Please try again.', 'error')
      }
    },
    [modals, moveToPositionMutation, authoritativeActiveCount, showToast],
  )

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
          shufflePending={shuffleQueueMutation.isPending}
          onShuffle={actions.requestShuffle}
          onCreateThread={modals.showCreateModal}
          onAddFromComicVine={modals.showAddSeriesComicVineModal}
          onBulkMapSeries={bulkMapping.openBulkMap}
          bulkMapDisabled={bulkMapping.bulkMapDisabled}
          sortBy={sortBy}
          onSortChange={browse.setSortBy}
          browseFilter={browseFilter}
          onBrowseFilterChange={browse.setBrowseFilter}
          searchQuery={searchQuery}
          onSearchChange={browse.setSearchQuery}
        />
        <LibrarySearchPanel initialScope="queue" />
        <QueueBulkReadOperations />
        {mobileAddEnabled && (
          <button
            type="button"
            onClick={modals.showCreateModal}
            className="md:hidden fixed bottom-[calc(6rem_+_env(safe-area-inset-bottom))] right-4 h-14 w-14 rounded-full bg-[var(--theme-primary-action)] text-[var(--theme-primary-action-text)] font-black text-3xl shadow-[0_4px_20px_color-mix(in_srgb,var(--theme-primary-action)_40%,transparent)] z-50 flex items-center justify-center hover:bg-[var(--theme-primary-action-hover)] transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] focus-visible:ring-offset-2 focus-visible:ring-offset-[var(--theme-bg-page)]"
            aria-label="Add Series"
          >
            +
          </button>
        )}

        <QueueBoundaryNotice isError={boundaryError} onRetry={retryBoundaries} />
        <ReadingGraphProblemCard />

        <QueueList
          activeThreads={activeThreads}
          filteredThreads={
            (isSearching || isFiltering) && queueLoader.isPlaceholderData ? [] : filteredThreads
          }
          activeCount={authoritativeActiveCount}
          reorderError={actions.reorderError}
          renderItem={renderThreadCard}
          isSearching={isSearching || isFiltering}
          browseFilter={browseFilter}
          onClearBrowseFilter={() => browse.setBrowseFilter('all')}
          sentinelRef={sentinelRef}
          hasNextPage={!!nextPageToken}
          isLoading={queueListLoading}
          onAddSeries={modals.showCreateModal}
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
          onRestore={handleRestore}
          onRestoreGroup={handleRestoreGroup}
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
        />

        <DeleteThreadDialog
          thread={actions.pendingDeleteThread}
          isPending={actions.isDeletePending}
          error={actions.deleteError}
          onConfirm={() => void actions.confirmDelete()}
          onCancel={actions.cancelDelete}
        />

        <RemoveThreadDialog
          thread={actions.pendingRemoveThread}
          isPending={actions.isRemovePending}
          error={actions.removeError}
          onConfirm={() => void actions.confirmRemove()}
          onCancel={actions.cancelRemove}
        />

        <ShuffleQueueDialog
          isOpen={actions.isShuffleConfirmOpen}
          seriesCount={authoritativeActiveCount}
          isPending={shuffleQueueMutation.isPending}
          error={actions.shuffleError}
          onConfirm={() => void actions.confirmShuffle()}
          onCancel={actions.cancelShuffle}
        />

        <QueueBulkMapSeriesDialog {...bulkMapping.dialogProps} />
      </div>
    </PositionMenuProvider>
  )
}
