import { useEffect, useMemo } from 'react'
import { useLocation, useNavigate, useSearchParams } from 'react-router-dom'
import { keepPreviousData, useQuery, useQueryClient } from '@tanstack/react-query'
import { CblAdoptionConfirmModal } from '../../components/CblAdoptionConfirmModal'
import ReadingGraphOverlapDialog from '../../components/ReadingGraphOverlapDialog'
import { useCblSourceRelationships } from '../../hooks/useCblSourceRelationships'
import { exactReadingListMatch } from '../../utils/cblSourceRelationships'
import { queryKeys } from '../../query/queryKeys'
import { customCBLApi } from '../../services/api-custom-cbl'
import { SharedDefinitions } from '../../components/readingLists/SharedDefinitions'
import { IncludeMineToggle } from '../../components/readingLists/IncludeMineToggle'
import { CblSourceDetailPanel } from '../../components/CblSourceDetailPanel'
import { useIssueCards, indexIssueCards } from '../../hooks/useIssueCards'
import { cblSourcesApi } from '../../services/api-cbl-sources'
import { buildCblSeriesGroups } from '../../utils/cblAdoptionPlan'
import { catalogSourceTitle } from '../../utils/cblSourceDisplay'
import { isStaleBrowsePosition } from '../../utils/cblCatalogBrowse'
import { adoptionErrorMessage as errorMessage } from '../../utils/cblAdoptionErrors'
import { isObject, isString } from '../../utils/runtimeChecks'
import { cblBrowseResultState } from '../../utils/cblBrowseResultState'
import { FALLBACK_SOURCE_TITLE, PAGE_SIZE, browseHref, catalogErrorState } from './browseHelpers'
import { CblBrowseResults } from './CblBrowseResults'
import { CblSourceChecklist } from './CblSourceChecklist'
import { CblSourcePreviewPanel } from './CblSourcePreviewPanel'
import { cblBrowseActions } from './cblBrowseActions'
import { cblChecklistActions } from './cblChecklistActions'
import { cblCommitActions } from './cblCommitActions'
import { cblCommitError, cblCommitState } from './cblCommitState'
import { useCblBrowserState } from './useCblBrowserState'
import { useCblChoiceMemory } from './useCblChoiceMemory'
import { useCblCommitFlow } from './useCblCommitFlow'
import { useCblReadingGraph } from './useCblReadingGraph'

/**
 * Standalone CBL browser: find a trusted reading-order source, preview its
 * consequences without mutation, then commit it into the reader's own
 * source-linked Reading List with one explicit decision. The first add creates
 * the list; a repeat add or a revised selection updates that same list ID.
 * Selecting the source is the data entry — the reader never re-types titles,
 * issue numbers, or source order, and no legacy Plan is involved.
 */
export default function CblBrowserPage() {
  const navigate = useNavigate()
  const location = useLocation()
  const discover = location.pathname === '/reading-lists'
  const queryClient = useQueryClient()
  const [searchParams, setSearchParams] = useSearchParams()

  // The browse position lives in the URL so preview opens in place and Back
  // restores the same folder, search, and page.
  const folder = searchParams.get('folder')?.trim() ?? ''
  const submittedQuery = searchParams.get('q')?.trim() ?? ''
  const requestedPage = Number.parseInt(searchParams.get('page') ?? '', 10)
  const page = Number.isInteger(requestedPage) && requestedPage > 0 ? requestedPage : 1
  // Opaque continuation from the server; page is only the display hint.
  const pageToken = searchParams.get('token') ?? undefined
  // A `list` query parameter opens one shared source list in place, so a
  // comparison result can link straight to the source detail it names.
  const requestedListId = searchParams.get('list')
  const parsedListId = requestedListId ? Number.parseInt(requestedListId, 10) : Number.NaN
  const deepLinkedListId = Number.isInteger(parsedListId) && parsedListId > 0 ? parsedListId : null
  // "Include my lists" is off by default and lives in the URL so Back/Forward
  // and search links keep the same ownership filter (#7355).
  const includeMine = discover && searchParams.get('include') === 'mine'
  const sharedOrders = discover && deepLinkedListId === null && searchParams.get('orders') === 'shared'

  const browserState = useCblBrowserState(submittedQuery, deepLinkedListId)
  const {
    queryDraft, setQueryDraft, customizing, setCustomizing, confirmOpen, setConfirmOpen, expandedGroups,
    staleReview, setStaleReview, commitMissingListId, ownedLink, restoredLinkRef, overlapChoices,
    setOverlapChoices, graphDialogOpen, setGraphDialogOpen, setGraphDialogContinuesAdd, commitSourceId,
    setCommitSourceId,
  } = browserState

  /**
   * Browse the shared catalog immediately: entering the page shows the root
   * folders and sources without requiring a search submission.
   */
  const browseQuery = useQuery({
    queryKey: queryKeys.cblSources.browse(folder, submittedQuery, page, pageToken),
    queryFn: () =>
      cblSourcesApi.browse({ folder, query: submittedQuery, page, pageSize: PAGE_SIZE, pageToken }),
    enabled: !sharedOrders,
    placeholderData: keepPreviousData,
    staleTime: 5 * 60 * 1000, // 5 minutes
    gcTime: 15 * 60 * 1000, // 15 minutes
  })
  const browsePage = browseQuery.data ?? null
  const browseStale = isStaleBrowsePosition(browsePage, browseQuery.isFetching, folder, submittedQuery, page)

  // A legacy page-only request resolves through the server's bounded keyset
  // walk and can land on a different page; adopt the served page in the URL so
  // Previous/Next step from the page actually shown instead of the stale one.
  const servedPage = !sharedOrders && browsePage && !browseQuery.isPlaceholderData ? browsePage.page : null
  useEffect(() => {
    if (servedPage === null || servedPage === page) return
    setSearchParams(
      (current) => {
        const params = new URLSearchParams(current)
        if (servedPage > 1) params.set('page', String(servedPage))
        else params.delete('page')
        params.delete('token')
        return params
      },
      { replace: true },
    )
  }, [servedPage, page, setSearchParams])
  const selectedSource =
    deepLinkedListId !== null
      ? (browsePage?.items.find((item) => item.id === deepLinkedListId) ?? null)
      : null
  const selectedSourceParts = selectedSource
    ? catalogSourceTitle(selectedSource.name, selectedSource.source_path)
    : null
  const selectedSourceTitle = selectedSourceParts
    ? (selectedSourceParts.title || FALLBACK_SOURCE_TITLE)
    : null
  const selectedSourceContext = selectedSourceParts?.context ?? ''

  const previewQuery = useQuery({
    queryKey: selectedSource
      ? queryKeys.cblSources.preview(selectedSource.id)
      : queryKeys.cblSources.preview(0),
    queryFn: () => {
      if (!selectedSource) throw new Error('Choose a shared reading list first.')
      return cblSourcesApi.preview(selectedSource.id)
    },
    enabled: selectedSource !== null,
    staleTime: 10 * 60 * 1000, // 10 minutes
    gcTime: 20 * 60 * 1000, // 20 minutes
  })

  // Existing Reading List relationships for the opened source. The exact
  // ordered match is the only relationship allowed to replace the default
  // new-list Add with an Open action (#6947).
  const relationshipsQuery = useCblSourceRelationships(deepLinkedListId)
  const exactRelationship = exactReadingListMatch(
    relationshipsQuery.data?.relationships ?? [],
  )

  /** Re-read the committed choices of the source-linked list on reopen. */
  const ownedListQuery = useQuery({
    queryKey: ownedLink
      ? queryKeys.customCBLs.detail(ownedLink.listId)
      : queryKeys.customCBLs.detail(0),
    queryFn: () => {
      if (!ownedLink) throw new Error('No linked Reading List.')
      return customCBLApi.get(ownedLink.listId)
    },
    enabled: ownedLink !== null,
    staleTime: 0,
    retry: false,
  })

  const { commitMutation, submit, saved } = useCblCommitFlow({
    state: browserState,
    deepLinkedListId,
    ownedListError: ownedListQuery.error,
    ownedListFetching: ownedListQuery.isFetching,
    previewData: previewQuery.data,
    queryClient,
    navigate,
  })

  const preview = useCblChoiceMemory({
    state: browserState,
    selectedSource,
    deepLinkedListId,
    previewData: previewQuery.data,
    saved,
    ownedList: ownedListQuery,
  })

  const isPreviewing = previewQuery.isFetching
  const isCommitting = commitMutation.isPending
  const seriesGroups = useMemo(() => (preview ? buildCblSeriesGroups(preview) : []), [preview])

  // Expanded rows naming an exact owned issue share one bounded card batch;
  // source-only or missing entries carry no owned card at all.
  const visibleOwnedIssueIds = useMemo(
    () => {
      const ids: number[] = []
      for (const group of seriesGroups) {
        if (!expandedGroups[group.id]) continue
        for (const entry of group.entries) {
          if (entry.adoption_class === 'existing' && entry.resolved_issue_id != null) {
            ids.push(entry.resolved_issue_id)
          }
        }
      }
      return ids
    },
    [seriesGroups, expandedGroups],
  )
  const ownedCardsQuery = useIssueCards(visibleOwnedIssueIds)
  const ownedCardsByIssue = useMemo(() => indexIssueCards(ownedCardsQuery.data), [ownedCardsQuery.data])

  const {
    graphQuery,
    graph,
    pendingOverlaps,
    pendingOverlapNames,
    graphLoading,
    graphUnavailable,
    graphCycleErrors,
  } = useCblReadingGraph(selectedSource?.id ?? null, preview, overlapChoices, setOverlapChoices)
  const catalogError = browseQuery.isError ? catalogErrorState(browseQuery.error) : null
  const commitError = cblCommitError({
    staleReview,
    hasSavedAttempt: Boolean(saved),
    commitMissingListId,
    mutationError: commitMutation.error,
    commitIsForViewedSource: commitSourceId === deepLinkedListId,
  })
  const previewError = previewQuery.error
    ? errorMessage(previewQuery.error, 'Unable to load this shared reading list.')
    : null

  const {
    applyBrowseState, resetSelectionState, search, clearSearch, toggleIncludeMine, openFolder, openPage,
    openSource,
  } = cblBrowseActions({
    state: browserState,
    discover, sharedOrders,
    folder,
    submittedQuery,
    page, pageToken,
    includeMine,
    isCommitting,
    commitMutation,
    selectedSourceId: selectedSource?.id ?? null,
    refetchPreview: () => { void previewQuery.refetch() },
    setSearchParams,
  })
  const {
    chooseEntry, chooseSeriesGroup, chooseAllSeries, toggleGroup, chooseOverlap, reviewOverlaps,
    finishOverlapDialog,
  } = cblChecklistActions({
    state: browserState,
    isCommitting,
    resetCommit: () => commitMutation.reset(),
    seriesGroups,
    graph,
    graphCycleErrorCount: graphCycleErrors.length,
  })

  const {
    summary,
    needsAttentionCount,
    overlapNotice,
    commitBlockedReason,
    commitBlocked,
    consequenceLine,
  } = cblCommitState({
    preview,
    graph,
    ownedLinked: ownedLink !== null,
    ownedListPending: ownedListQuery.isPending,
    ownedListError: ownedListQuery.isError,
    isPreviewing,
    isCommitting,
    staleReview,
    hasSavedAttempt: Boolean(saved),
    graphUnavailable,
    graphLoading,
    graphCycleErrorCount: graphCycleErrors.length,
    pendingOverlapCount: pendingOverlaps.length,
  })
  const {
    settledBrowsePage,
    firstShown,
    lastShown,
    resultCountPending,
    resultCountText,
    catalogTotal,
  } = cblBrowseResultState({
    browsePage,
    isPlaceholderData: browseQuery.isPlaceholderData || browseStale,
    isPending: browseQuery.isPending,
    isFetching: browseQuery.isFetching,
    hasCatalogError: catalogError !== null,
  })

  const { openConfirm, confirmCommit } = cblCommitActions({
    state: browserState,
    selectedSource,
    preview,
    commitBlocked,
    pendingOverlapCount: pendingOverlaps.length,
    graphData: graphQuery.data ?? null,
    ownedListVersion: ownedListQuery.data?.list_version,
    submit,
  })

  return (
    <section className="space-y-5" aria-labelledby="cbl-browser-heading">
      {!discover && <><h1 id="cbl-browser-heading" className="cover-wall-backing w-fit text-2xl font-black">Shared Reading Lists</h1><SharedDefinitions /></>}
      {discover && <h2 id="cbl-browser-heading" className="sr-only">Reading list discovery</h2>}
      <form onSubmit={search} className="flex flex-col gap-2 sm:flex-row">
        <label className="sr-only" htmlFor="cbl-browser-search">
          {discover ? 'Search reading lists' : 'Search source lists'}
        </label>
        <input
          id="cbl-browser-search"
          autoFocus={discover && deepLinkedListId === null}
          value={queryDraft}
          onChange={(event) => setQueryDraft(event.target.value)}
          placeholder={discover ? 'Search reading lists' : 'Search source lists'}
          maxLength={200}
          disabled={isCommitting}
          className="min-h-11 flex-1 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 text-[var(--theme-text-primary)] disabled:opacity-50"
        />
        <button
          type="submit"
          disabled={isCommitting}
          className="min-h-11 rounded-xl bg-[var(--theme-continuity-accent)] px-4 text-sm font-black text-[var(--theme-primary-action-text)] disabled:opacity-50"
        >
          Search
        </button>
      </form>
      {discover && <IncludeMineToggle checked={includeMine} disabled={isCommitting} onChange={toggleIncludeMine} />}
      {discover && deepLinkedListId === null && <button type="button" className="min-h-11 rounded-lg border border-[var(--theme-border)] px-3 text-sm font-bold" disabled={isCommitting}
        onClick={() => setSearchParams(current => { const next = new URLSearchParams(current); if (sharedOrders) next.delete('orders'); else next.set('orders', 'shared'); return next })}>
        {sharedOrders ? 'Browse catalog folders' : 'Browse shared orders'}
      </button>}

      {deepLinkedListId !== null ? (
        <div className="space-y-4">
          {previewError && (
            <p role="alert" className="text-sm text-[var(--theme-danger)]">
              {previewError}
            </p>
          )}

          {staleReview && selectedSource && (
            <button
              type="button"
              disabled={isCommitting}
              onClick={() => {
                setStaleReview(false)
                void previewQuery.refetch()
              }}
              className="min-h-11 rounded-xl border border-[var(--theme-border)] px-4 text-sm font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)] disabled:opacity-50"
            >
              Refresh preview
            </button>
          )}

          {selectedSource && selectedSourceTitle && (
            <CblSourcePreviewPanel
              sourceTitle={selectedSourceTitle}
              sourceContext={selectedSourceContext}
              preview={preview}
              ownedListId={ownedLink?.listId ?? null}
              ownedListName={ownedListQuery.data?.name ?? null}
              choicesRestored={restoredLinkRef.current !== null}
              isPreviewing={isPreviewing}
              consequenceLine={consequenceLine}
              needsAttentionCount={needsAttentionCount}
              graph={graph}
              graphUnavailable={graphUnavailable}
              graphCycleErrorCount={graphCycleErrors.length}
              graphBusy={graphQuery.isFetching}
              overlapChoices={overlapChoices}
              overlapNotice={overlapNotice}
              isCommitting={isCommitting}
              relationships={relationshipsQuery.isSuccess ? relationshipsQuery.data.relationships : null}
              hasSavedAttempt={Boolean(saved)}
              actions={{
                exactRelationship,
                ownedListId: ownedLink?.listId ?? null,
                isCommitting,
                commitBlocked,
                commitBlockedReason,
                pendingOverlapCount: pendingOverlaps.length,
                pendingOverlapNames,
                commitError,
                onOpenConfirm: openConfirm,
                customizing,
                onToggleCustomizing: () => setCustomizing((current) => !current),
                previewAvailable: preview !== null,
              }}
              checklist={customizing && preview ? (
                <CblSourceChecklist
                  seriesGroups={seriesGroups}
                  expandedGroups={expandedGroups}
                  ownedCardsByIssue={ownedCardsByIssue}
                  isCommitting={isCommitting}
                  onChooseAllSeries={chooseAllSeries}
                  onChooseSeriesGroup={chooseSeriesGroup}
                  onToggleGroup={toggleGroup}
                  onChooseEntry={chooseEntry}
                />
              ) : null}
              onRetryGraph={() => void graphQuery.refetch()}
              onReviewOverlaps={reviewOverlaps}
              onRetrySave={() => {
                if (!saved) return
                setCommitSourceId(saved.sourceId)
                submit()
              }}
            />
          )}

          <CblSourceDetailPanel
            listId={deepLinkedListId}
            {...(isObject(location.state) && isString(location.state.from)
              ? {}
              : {
                  backHref: browseHref(folder, submittedQuery, page, discover, includeMine, pageToken),
                  // `CblSourceDetailPanel` already prefixes "Back to", so the
                  // label is the destination only — at the root too.
                  backLabel: 'results',
                })}
          />
        </div>
      ) : sharedOrders ? (
        <>
          {submittedQuery && <div className="flex items-center gap-2 text-sm"><span>Searching shared orders for “{submittedQuery}”.</span><button type="button" className="min-h-11 underline" onClick={clearSearch}>Clear search</button></div>}
          <SharedDefinitions discoveryQuery={submittedQuery} position={browseHref(folder, submittedQuery, page, true, includeMine, pageToken)} sources={browsePage?.items ?? []} includeMine={includeMine} onIncludeMine={() => toggleIncludeMine(true)} embedded />
        </>
      ) : (
        <CblBrowseResults
          folder={folder}
          submittedQuery={submittedQuery}
          page={page}
          browsePage={browsePage}
          browseIsPending={browseQuery.isPending}
          browseIsPlaceholderData={browseQuery.isPlaceholderData}
          browseStale={browseStale}
          catalogError={catalogError}
          isCommitting={isCommitting}
          resultCountText={resultCountText}
          catalogTotal={catalogTotal}
          settledBrowsePage={settledBrowsePage}
          firstShown={firstShown}
          lastShown={lastShown}
          resultCountPending={resultCountPending}
          onClearSearch={clearSearch}
          onRecoverCatalog={() => {
            if (catalogError?.recover === 'browse-root') {
              resetSelectionState()
              applyBrowseState({ folder: '', query: '', page: 1, include: includeMine })
              return
            }
            void browseQuery.refetch()
          }}
          onOpenFolder={openFolder}
          onOpenSource={openSource}
          onOpenPage={(nextPage) =>
            openPage(
              nextPage,
              (nextPage > page
                ? browsePage?.next_page_token
                : browsePage?.previous_page_token) ?? undefined,
            )
          }
        />
      )}

      {graph && (
        <ReadingGraphOverlapDialog
          isOpen={graphDialogOpen}
          preview={graph}
          choices={overlapChoices}
          onChoose={chooseOverlap}
          onClose={() => {
            setGraphDialogOpen(false)
            setGraphDialogContinuesAdd(false)
          }}
          onDone={finishOverlapDialog}
          busy={graphQuery.isFetching}
        />
      )}

      <CblAdoptionConfirmModal
        isOpen={confirmOpen}
        listId={ownedLink?.listId ?? null}
        listName={ownedListQuery.data?.name ?? null}
        sourceTitle={selectedSourceTitle}
        consequenceLine={overlapNotice ? [consequenceLine, overlapNotice].filter(Boolean).join(' ') : consequenceLine}
        beforeLine={
          ownedLink
            ? `${ownedListQuery.data?.name?.trim() || 'Your Reading List'} · ${ownedListQuery.data?.issue_count ?? 'saved'} ${ownedListQuery.data?.issue_count === 1 ? 'issue' : 'issues'}`
            : 'No Reading List has been created for this source yet.'
        }
        afterLine={
          summary
            ? `${summary.final_adopted_count} issues in the owned Reading List · read status, ratings and manual entries preserved`
            : null
        }
        onClose={() => setConfirmOpen(false)}
        onConfirm={confirmCommit}
      />

    </section>
  )
}
