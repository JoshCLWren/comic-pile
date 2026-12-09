import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import Modal from './Modal'
import { useComicVineSearch } from '../hooks/useComicVineSearch'
import type { ComicVineSeriesResult } from '../services/api-comicvine'
import {
  useQueueMappingOriginIssue,
  useQueueSeriesMappingCommit,
  useQueueSeriesMappingPreview,
} from '../hooks/useQueueSeriesMapping'
import {
  bulkApprovableSeriesMappingRows,
  isOwnedSeriesMappingRow,
  seriesMappingScopeMessage,
} from '../services/api-series-mapping'
import type {
  SeriesMappingClassification,
  SeriesMappingPreviewRow,
} from '../services/api-series-mapping'
import { getApiErrorDetail, isIndeterminateApiOutcome } from '../utils/apiError'
import { formatIssueCount } from '../utils/formatIssueCount'

/**
 * Why a series could not be mapped in this pass, or why its outcome is
 * unconfirmed (issue #3922).
 *
 * A bulk run reports these instead of a bare "skipped" so its results can tell
 * the reader which series still need attention and which ones could not be
 * attempted at all. `commit_outcome_unknown` covers a lost response or server
 * error where the mapping may already have saved (issue #3776): claiming the
 * save failed would be false, so the bulk run leaves the series for review
 * with that reason instead.
 */
export type SeriesMappingFailure =
  | 'origin_unavailable'
  | 'no_tracked_issues'
  | 'preview_unavailable'
  | 'scope_unavailable'
  | 'commit_failed'
  | 'commit_outcome_unknown'

/**
 * Compact readout for the position of one series inside a bulk run (issue #3922).
 *
 * A forty-series pass is unusable without it: the reader cannot tell how big the
 * batch is, how far through they are, or what the run has already settled.
 */
export interface SeriesBatchProgress {
  /** 1-based position of this series in the batch. */
  position: number
  /** Series captured in this batch. */
  total: number
  /** Series already mapped in this run. */
  mapped: number
  /** Series the reader skipped for manual review. */
  skipped: number
  /** Series that could not be mapped in this pass. */
  failed: number
}

interface QueueMapSeriesDialogProps {
  isOpen: boolean
  threadId: number
  threadTitle: string
  onClose: () => void
  onMapped: (confirmedIssueIds: number[]) => void
  /**
   * Optional batch affordance. When the host runs several series in one pass, a
   * series with no safe matches (or that cannot be loaded) must not trap the
   * reader on the current step. The host supplies this to record the series as
   * needing review and advance. Standalone single-series callers omit it.
   */
  onSkip?: () => void
  /**
   * Optional batch report for a series this pass could not map at all.
   *
   * The host advances the run and records the reason, which is what makes the
   * run's per-series results distinguish "left for review" from "failed".
   * Standalone single-series callers omit it.
   */
  onFailed?: (reason: SeriesMappingFailure) => void
  /**
   * Optional bulk-run position rendered above the step content. Hosts that map
   * one series at a time omit it.
   */
  batchProgress?: SeriesBatchProgress
  /** A partial Queue scope is warned inside this active modal, not behind its overlay. */
  batchIncomplete?: boolean
  /**
   * Optional bulk-run exit. Without it the results screen is only reachable
   * after every series is processed, which traps a reader in a long batch
   * (#3922). Hosts that run one series at a time omit it.
   */
  onFinishBatch?: () => void
}

type DialogStep = 'search' | 'preview'

const SEARCH_PAGE_SIZE = 20
const SEARCH_DEBOUNCE_MS = 300

function stripParenthesizedYears(title: string): string {
  return title.replace(/\((\d{4}(-\d{4})?)\)/g, '').trim()
}

function seriesMetaText(series: ComicVineSeriesResult): string {
  const parts = [
    series.publisher,
    series.start_year ? `${series.start_year}` : null,
    series.issue_count ? formatIssueCount(series.issue_count) : null,
  ].filter((part): part is string => part !== null)
  return parts.join(' · ')
}

const STATUS_LABEL: Record<SeriesMappingClassification, string> = {
  already_confirmed: 'Linked',
  safe_exact_match: 'Exact match',
  needs_review_ambiguous: 'Needs review',
  needs_review_conflict: 'Conflict',
  unresolved: 'No match',
  excluded_special: 'Special',
}

const STATUS_ACCENT_CLASS: Record<SeriesMappingClassification, string> = {
  already_confirmed: 'border-[var(--theme-border)] text-[var(--theme-text-muted)]',
  safe_exact_match: 'border-[var(--theme-comic-accent)]/40 text-[var(--theme-comic-accent)]',
  needs_review_ambiguous: 'border-[var(--theme-warning)]/40 text-[var(--theme-warning)]',
  needs_review_conflict: 'border-[var(--theme-danger)]/40 text-[var(--theme-danger)]',
  unresolved: 'border-[var(--theme-border)] text-[var(--theme-text-dim)]',
  excluded_special: 'border-[var(--theme-border)] text-[var(--theme-text-dim)]',
}

/**
 * Commit refusals that mean the preview the reader approved is no longer current.
 *
 * The preview token is user-bound and expires, so these re-read the plan instead of
 * retrying a request the server will refuse again.
 */
const STALE_PREVIEW_DETAILS = new Set(['preview_expired', 'preview_stale'])

/**
 * Safe, reader-facing explanations for per-row outcomes (#6346). A partial
 * commit always names what happened to each group instead of collapsing a
 * mixed result into a generic failure or "nothing changed".
 */
const COVER_REASON_LABEL: Record<string, string> = {
  provider_not_configured: 'ComicVine is not configured here',
  provider_has_no_artwork: 'ComicVine has no usable cover',
  cover_hydration_limit: 'the bounded cover lookup stopped before this issue',
}

const REFUSED_REASON_LABEL: Record<string, string> = {
  row_not_approvable: 'the row is no longer safe to approve',
  row_identity_changed: 'the provider identity changed after preview',
  confirmed_mapping_conflict: 'the issue already has a different confirmed mapping',
  duplicate_identity: 'two approved rows point at the same provider issue',
  provider_mismatch: 'the row belongs to a different provider',
  row_not_applicable: 'the issue is no longer available',
}

function uniqueReasonLabels(
  values: readonly (string | null | undefined)[],
  labels: Record<string, string>,
  fallback: string,
): string[] {
  const unique = new Set<string>()
  for (const value of values) {
    if (!value) continue
    unique.add(labels[value] ?? fallback)
  }
  return [...unique]
}

function issueNumberLabel(row: SeriesMappingPreviewRow): string {
  return row.issue_number ? `#${row.issue_number}` : 'Unnumbered'
}

/**
 * Thread-level ComicVine repair entry point for Queue rows (issue #2773).
 *
 * The indicator shows mapping health from the paginated Queue response; this dialog
 * is the `Map series` repair side. It searches provider volumes for the thread title,
 * requests the shared read-only series-mapping preview (#2721) anchored on the
 * thread's origin issue, and commits only the rows the preview classified as safe
 * exact matches (#2722). Ambiguous, conflicting, unresolved, and special rows stay
 * untouched and are reported. Canceling or failing never mutates Queue state; a
 * successful commit refreshes the Queue through the shared commit hook so the
 * indicator updates without a hard reload.
 *
 * Provider and issue requests start only when the reader opens this dialog. Queue
 * rendering itself makes no per-card requests.
 *
 * A host that steps through several series (the Queue's bulk `Map Series` run,
 * issue #3922) also supplies `batchProgress`, `onFinishBatch`, and `onFailed`.
 * Those make a long batch legible (position and running counts), reachable
 * without processing every series, and report a series that could not be mapped
 * as a failure rather than a deliberate skip.
 */
export default function QueueMapSeriesDialog({
  isOpen,
  threadId,
  threadTitle,
  onClose,
  onMapped,
  onSkip,
  onFailed,
  batchProgress,
  batchIncomplete = false,
  onFinishBatch,
}: QueueMapSeriesDialogProps) {
  const [step, setStep] = useState<DialogStep>('search')
  const [query, setQuery] = useState(threadTitle)
  const [searchTerm, setSearchTerm] = useState(() => stripParenthesizedYears(threadTitle))
  const [selectedSeries, setSelectedSeries] = useState<ComicVineSeriesResult | null>(null)
  const [uncheckedRowIds, setUncheckedRowIds] = useState<ReadonlySet<string>>(() => new Set())
  const queryDebounceRef = useRef<ReturnType<typeof setTimeout> | null>(null)

  const searchQuery = useComicVineSearch({
    query: searchTerm,
    pageSize: SEARCH_PAGE_SIZE,
    enabled: isOpen && step === 'search',
  })

  const originQuery = useQueueMappingOriginIssue(isOpen ? threadId : null, isOpen)
  const originIssueId = originQuery.data?.id ?? null
  // The preview anchors on one owned issue. While the anchor is unknown the
  // volume list stays disabled so the reader can never reach a preview step
  // that cannot load.
  const originReady = originQuery.isSuccess && originQuery.data !== null

  const preview = useQueueSeriesMappingPreview(
    originIssueId,
    'comicvine',
    selectedSeries ? String(selectedSeries.comicvine_volume_id) : null,
    isOpen && step === 'preview' && selectedSeries !== null,
  )
  const commit = useQueueSeriesMappingCommit()

  

  

  useEffect(() => {
    if (isOpen) {
      const initial = stripParenthesizedYears(threadTitle)
      setStep('search')
      setQuery(initial)
      setSearchTerm(initial)
      setSelectedSeries(null)
      setUncheckedRowIds(new Set())
      commit.reset()
    }
    // Reset only on open transitions; the search query is stable.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isOpen, threadId])

  useEffect(
    () => () => {
      if (queryDebounceRef.current) clearTimeout(queryDebounceRef.current)
    },
    [threadId, isOpen],
  )

  const handleQueryChange = useCallback((value: string) => {
    // The input stays responsive, but only the debounced value reaches the
    // provider search hook so each typed prefix does not spend a ComicVine
    // request against the shared hourly budget (issue #3484 review).
    setQuery(value)
    if (queryDebounceRef.current) clearTimeout(queryDebounceRef.current)
    queryDebounceRef.current = setTimeout(() => {
      setSearchTerm(value)
    }, SEARCH_DEBOUNCE_MS)
  }, [])

  const {
    hasNextPage: searchHasNextPage,
    isFetching: isSearchFetching,
    isPlaceholderData: isSearchPlaceholder,
    fetchNextPage,
    data: searchData,
    isLoading: isSearchLoading,
    error: searchError,
  } = searchQuery

  // Flatten the infinite pages into one deduplicated list. React Query retains
  // the previous pages while a new query settles, so a provider page that
  // overlaps the prior one must not render the same volume twice.
  const searchResults = useMemo(() => {
    const seen = new Set<number>()
    const unique: ComicVineSeriesResult[] = []
    for (const page of searchData?.pages ?? []) {
      for (const series of page.results) {
        if (seen.has(series.comicvine_volume_id)) continue
        seen.add(series.comicvine_volume_id)
        unique.push(series)
      }
    }
    return unique
  }, [searchData])
  const hasSearchText = query.trim().length > 0
  // While a debounced re-search is in flight, React Query keeps the previous
  // results as placeholder data but reports no next page for the *new* query.
  // Keep the load-more control visible (disabled) so the list does not jump.
  const showLoadMore =
    hasSearchText && (searchHasNextPage || (isSearchPlaceholder && isSearchFetching))

  const handleLoadMore = useCallback(() => {
    if (searchHasNextPage && !isSearchFetching) {
      void fetchNextPage()
    }
  }, [searchHasNextPage, isSearchFetching, fetchNextPage])

  const handleSelectSeries = useCallback((series: ComicVineSeriesResult) => {
    setSelectedSeries(series)
    setUncheckedRowIds(new Set())
    commit.reset()
    setStep('preview')
  }, [commit])

  const handleBackToSearch = useCallback(() => {
    setStep('search')
    setSelectedSeries(null)
    commit.reset()
  }, [commit])

  const rows = useMemo(() => preview.data?.rows ?? [], [preview.data])
  const ownedRows = useMemo(() => rows.filter(isOwnedSeriesMappingRow), [rows])
  const approvableRows = useMemo(() => bulkApprovableSeriesMappingRows(rows), [rows])
  const providerInventoryCount = rows.length - ownedRows.length

  const selectedRowIds = useMemo(
    () =>
      approvableRows
        .filter((row) => row.default_selected && !uncheckedRowIds.has(row.row_id))
        .map((row) => row.row_id),
    [approvableRows, uncheckedRowIds],
  )
  const includesMetadataRefresh = approvableRows.some(
    (row) => row.metadata_refresh_required && selectedRowIds.includes(row.row_id),
  )

  // The preview token is unique per preview and already embeds its issue time, so
  // deriving the key from it keeps one idempotency key across retries of the same
  // approval while a re-read preview naturally produces a fresh one.
  const previewToken = preview.data?.preview_token ?? null
  const idempotencyKey =
    previewToken && originIssueId != null && selectedSeries != null
      ? `queue-mapping-${threadId}-${originIssueId}-${selectedSeries.comicvine_volume_id}-${preview.data?.issued_at ?? 0}`
      : null

  const commitErrorDetail = commit.isError ? getApiErrorDetail(commit.error) : null
  const previewIsStale = commitErrorDetail !== null && STALE_PREVIEW_DETAILS.has(commitErrorDetail)
  const commitOutcomeUnknown = commit.isError && isIndeterminateApiOutcome(commit.error)

  const commitMessage = (() => {
    if (!commit.isError) return null
    if (previewIsStale) return 'That preview is out of date. Reviewing the series again.'
    if (commitOutcomeUnknown) {
      // A lost response does not prove nothing changed: the mappings may have committed.
      // Approving again replays the same idempotency key, so retrying is safe.
      return 'Could not confirm the mapping result. Any saved mappings are safe; map again to replay the request.'
    }
    return 'Could not map the series. Nothing was changed.'
  })()

  // The reason this series cannot be mapped in the current step, when one
  // applies. A bulk run records it as a failed series instead of a skipped one,
  // so its results can separate "left for review" from "could not be attempted"
  // (issue #3922). Every condition below is visible on screen already; this
  // only classifies the state the reader is looking at.
  const failureReason = ((): SeriesMappingFailure | null => {
    if (step === 'search') {
      if (originQuery.isError) return 'origin_unavailable'
      if (originQuery.isSuccess && originQuery.data === null) return 'no_tracked_issues'
      return null
    }
    if (preview.isError) return 'preview_unavailable'
    if (preview.data?.scope.status === 'unavailable') return 'scope_unavailable'
    // A refused commit left this series unmapped. A stale preview is still
    // recoverable (the dialog re-reads it), so it stays a review case. An
    // indeterminate outcome may have saved the mapping (issue #3776), so it is
    // reported as unconfirmed rather than claiming the save failed.
    if (commit.isError && !previewIsStale) {
      return commitOutcomeUnknown ? 'commit_outcome_unknown' : 'commit_failed'
    }
    return null
  })()

  const canReportFailure = failureReason !== null && onFailed !== undefined

  // The advance action exists whenever a bulk host can record an outcome, and
  // it carries a failure label exactly when this series could not be mapped.
  const canAdvance = onSkip !== undefined || canReportFailure

  /**
   * Advances past this series. In bulk mode the outcome is a failure when the
   * series could not be mapped in this pass, and a deliberate skip otherwise.
   */
  const handleSkip = () => {
    if (failureReason !== null && onFailed) {
      onFailed(failureReason)
      return
    }
    onSkip?.()
  }

  // An unconfirmed save may have applied, so advancing from here is not a
  // "could not map" failure — the results leave the series for review with the
  // unconfirmed reason.
  const skipLabel =
    failureReason === 'commit_outcome_unknown'
      ? 'Could not confirm — leave for review'
      : canReportFailure
        ? 'Could not map — skip this series'
        : 'Skip / needs review'

  const toggleRow = (rowId: string, checked: boolean) => {
    setUncheckedRowIds((previous) => {
      const next = new Set(previous)
      if (checked) {
        next.delete(rowId)
      } else {
        next.add(rowId)
      }
      return next
    })
  }

  const approveSelected = () => {
    if (!previewToken || !idempotencyKey || selectedRowIds.length === 0) return
    commit.mutate(
      {
        preview_token: previewToken,
        idempotency_key: idempotencyKey,
        approved_row_ids: selectedRowIds,
      },
      {
        onSuccess: (result) => {
          onMapped(result.confirmed_issue_ids)
        },
        onError: (error) => {
          // A stale or expired preview cannot be re-committed, so re-read the plan
          // instead of leaving the reader with a dead approval.
          if (STALE_PREVIEW_DETAILS.has(getApiErrorDetail(error))) {
            commit.reset()
            setUncheckedRowIds(new Set())
            void preview.refetch()
          }
        },
      },
    )
  }

  const dialogTitle = step === 'search' ? 'Map Series' : 'Review Series Mapping'

  return (
    <Modal isOpen={isOpen} title={dialogTitle} onClose={onClose} size="large">
      <div data-testid="queue-map-series-dialog">
        {batchIncomplete && (
          <p
            role="alert"
            data-testid="queue-map-series-incomplete-warning"
            className="mb-3 rounded-lg border border-[var(--theme-warning)]/40 bg-[var(--theme-bg-panel)] p-3 text-sm text-[var(--theme-text-primary)]"
          >
            Part of the queue could not be loaded, so this run may not cover every series that
            needs a ComicVine match. Reopen Map Series once the queue finishes loading to include
            the rest.
          </p>
        )}
        {batchProgress && (
          <div
            className="flex flex-wrap items-center justify-between gap-x-3 gap-y-2 border-b border-[var(--theme-border)] pb-3"
            data-testid="queue-map-series-batch-progress"
          >
            <div className="min-w-0">
              {/* Status readout for the bulk run, so a long batch stays navigable. */}
              <p className="text-[10px] font-black uppercase tracking-widest text-[var(--theme-text-dim)]">
                Series {batchProgress.position} of {batchProgress.total}
              </p>
              <p
                className="text-xs text-[var(--theme-text-muted)]"
                data-testid="queue-map-series-batch-counts"
              >
                {batchProgress.mapped} mapped · {batchProgress.skipped} skipped ·{' '}
                {batchProgress.failed} failed
              </p>
            </div>
            {onFinishBatch && (
              <button
                type="button"
                onClick={onFinishBatch}
                data-testid="queue-map-series-finish-batch"
                className="min-h-11 rounded-xl px-4 text-sm font-bold text-[var(--theme-text-primary)] border border-[var(--theme-border)] hover:bg-[var(--theme-bg-hover)] transition"
              >
                Finish &amp; show results
              </button>
            )}
          </div>
        )}
        {step === 'search' && (
          <div className="space-y-4">
            <p className="text-sm text-[var(--theme-text-muted)]">
              Find the ComicVine volume for{' '}
              <span className="font-bold text-[var(--theme-text-primary)]">{threadTitle}</span>. Nothing changes
              until you review and approve the mapping plan.
            </p>
            <input
              type="search"
              value={query}
              onChange={(event) => handleQueryChange(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === 'Enter' && query.trim()) {
                  // Search is handled automatically by the query hook
                }
              }}
              placeholder="Search ComicVine volumes"
              aria-label="Search ComicVine volumes"
              data-testid="queue-map-series-search-input"
              className="w-full min-h-11 rounded-xl px-4 text-sm text-[var(--theme-text-primary)] bg-[var(--theme-bg-panel)]/50 border border-[var(--theme-border)]/50 placeholder:text-[var(--theme-text-muted)] focus:outline-none focus:border-[var(--theme-primary-action)]/50"
            />
            {searchError && (
              <p
                role="alert"
                className="rounded-lg bg-[var(--theme-error)]/20 border-[var(--theme-error)]/40 p-3 text-sm text-[var(--theme-text-primary)]"
              >
                Failed to search ComicVine. Please try again.
              </p>
            )}
            {originQuery.isError && (
              <p
                role="alert"
                className="rounded-lg bg-[var(--theme-error)]/20 border-[var(--theme-error)]/40 p-3 text-sm text-[var(--theme-text-primary)]"
              >
                This series could not be loaded for mapping. Please try again.
              </p>
            )}
            {originQuery.isSuccess && originQuery.data === null && (
              <p className="rounded-lg bg-[var(--theme-bg-panel)]/40 border border-[var(--theme-border)]/50 p-3 text-sm text-[var(--theme-text-muted)]">
                This series has no tracked issues to map.
              </p>
            )}
            {hasSearchText && isSearchFetching && searchResults.length === 0 && (
              <div className="flex justify-center py-6" aria-label="Searching">
                <div className="w-5 h-5 border-2 border-[var(--theme-warning)]/30 border-t-[var(--theme-warning)] rounded-full animate-spin" />
              </div>
            )}
            {hasSearchText &&
              !isSearchFetching &&
              !isSearchLoading &&
              searchResults.length === 0 &&
              !searchError && (
                <p className="text-sm text-[var(--theme-text-dim)]">No volumes matched that search.</p>
              )}
            {hasSearchText && (
              <ul className="space-y-2 max-h-72 overflow-y-auto overscroll-contain">
                {searchResults.map((series) => {
                  const meta = seriesMetaText(series)
                  return (
                    <li key={series.comicvine_volume_id}>
                      <button
                        type="button"
                        onClick={() => handleSelectSeries(series)}
                        disabled={!originReady || isSearchPlaceholder}
                        data-testid="queue-map-series-result"
                        aria-label={meta ? `${series.name} - ${meta}` : series.name}
                        className="w-full text-left rounded-xl bg-[var(--theme-bg-panel)]/50 border border-[var(--theme-border)]/50 p-3 hover:border-[var(--theme-comic-accent)]/50 hover:bg-[var(--theme-bg-hover)] transition disabled:opacity-50"
                      >
                        <span className="block text-sm font-bold text-[var(--theme-text-primary)]">{series.name}</span>
                        {meta && <span className="block text-xs text-[var(--theme-text-dim)]">{meta}</span>}
                      </button>
                    </li>
                  )
                })}
              </ul>
            )}
            {showLoadMore && (
              <button
                type="button"
                onClick={handleLoadMore}
                disabled={isSearchFetching}
                data-testid="queue-map-series-load-more"
                className="w-full min-h-11 rounded-xl px-4 text-sm font-bold text-[var(--theme-text-primary)] bg-[var(--theme-bg-panel)]/60 border border-[var(--theme-border)]/50 hover:bg-[var(--theme-bg-hover)] transition disabled:opacity-50"
              >
                {isSearchFetching ? 'Loading...' : 'Show more volumes'}
              </button>
            )}
            {canAdvance && (
              <button
                type="button"
                onClick={handleSkip}
                data-testid="queue-map-series-skip"
                className="w-full min-h-11 rounded-xl px-4 text-sm font-bold text-[var(--theme-text-muted)] border border-[var(--theme-border)] hover:bg-[var(--theme-bg-hover)] transition"
              >
                {skipLabel}
              </button>
            )}
          </div>
        )}

        {step === 'preview' && selectedSeries && (
          <div className="space-y-4" data-testid="queue-map-series-preview">
            <p className="text-sm text-[var(--theme-text-muted)]">
              Mapping plan for{' '}
              <span className="font-bold text-[var(--theme-text-primary)]">{selectedSeries.name}</span>. Only exact
              matches are selected; review-needed rows stay untouched.
            </p>
            {approvableRows.some((row) => row.metadata_refresh_required) && (
              <p className="text-sm text-[var(--theme-text-muted)]">
                Some existing links have no issue details or cover. Update them together from
                this verified ComicVine volume; you do not need to remove the links first.
              </p>
            )}
            <button
              type="button"
              onClick={handleBackToSearch}
              data-testid="queue-map-series-back"
              className="text-xs font-bold uppercase tracking-wider text-[var(--theme-text-muted)] underline underline-offset-2 hover:text-[var(--theme-text-primary)] transition-colors"
            >
              Choose a different volume
            </button>

            {preview.isPending && (
              <div className="flex justify-center py-6" aria-label="Loading mapping plan">
                <div className="w-5 h-5 border-2 border-[var(--theme-warning)]/30 border-t-[var(--theme-warning)] rounded-full animate-spin" />
              </div>
            )}

            {preview.isError && (
              <div className="space-y-3">
                <p
                  role="alert"
                  className="rounded-lg bg-[var(--theme-error)]/20 border-[var(--theme-error)]/40 p-3 text-sm text-[var(--theme-text-primary)]"
                >
                  The mapping plan could not be loaded. Nothing was changed.
                </p>
                {/* A provider outage or a transient fetch failure is recoverable, so the
                    failing volume keeps a Try-again path instead of forcing a different
                    volume (issue #3504). */}
                <div className="flex flex-col gap-2 sm:flex-row">
                  <button
                    type="button"
                    onClick={onClose}
                    data-testid="queue-map-series-dismiss"
                    className="min-h-11 flex-1 rounded-xl px-4 text-sm font-bold text-[var(--theme-text-primary)] bg-[var(--theme-bg-panel)]/60 border border-[var(--theme-border)]/50 hover:bg-[var(--theme-bg-hover)] transition"
                  >
                    Done
                  </button>
                  <button
                    type="button"
                    onClick={() => void preview.refetch()}
                    disabled={preview.isFetching}
                    data-testid="queue-map-series-retry"
                    className="min-h-11 flex-1 rounded-xl px-4 text-sm font-bold text-[var(--theme-primary-action-text)] bg-[var(--theme-primary-action)] hover:bg-[var(--theme-primary-action-hover)] transition disabled:opacity-50"
                  >
                    {preview.isFetching ? 'Retrying...' : 'Try again'}
                  </button>
                  {canAdvance && (
                    <button
                      type="button"
                      onClick={handleSkip}
                      data-testid="queue-map-series-skip"
                      className="min-h-11 flex-1 rounded-xl px-4 text-sm font-bold text-[var(--theme-text-muted)] border border-[var(--theme-border)] hover:bg-[var(--theme-bg-hover)] transition"
                    >
                      {skipLabel}
                    </button>
                  )}
                </div>
              </div>
            )}

            {preview.data && preview.data.scope.status === 'unavailable' && (
              <div className="space-y-3">
                <p className="rounded-lg bg-[var(--theme-bg-panel)]/40 border border-[var(--theme-border)]/50 p-3 text-sm text-[var(--theme-text-muted)]">
                  {seriesMappingScopeMessage(preview.data.scope.basis)}
                </p>
                <div className="flex flex-col gap-2 sm:flex-row">
                  {preview.data.scope.basis === 'provider_roster_unavailable' && (
                    <button
                      type="button"
                      onClick={() => void preview.refetch()}
                      disabled={preview.isFetching}
                      className="min-h-11 rounded-xl border border-[var(--theme-border)] px-4 text-sm font-bold text-[var(--theme-text)] hover:bg-[var(--theme-bg-hover)]"
                    >
                      Try again
                    </button>
                  )}
                  <button
                    type="button"
                    onClick={onClose}
                    data-testid="queue-map-series-dismiss"
                    className="min-h-11 flex-1 rounded-xl px-4 text-sm font-bold text-[var(--theme-text-primary)] bg-[var(--theme-bg-panel)]/60 border border-[var(--theme-border)]/50 hover:bg-[var(--theme-bg-hover)] transition"
                  >
                    Done
                  </button>
                  {canAdvance && (
                    <button
                      type="button"
                      onClick={handleSkip}
                      data-testid="queue-map-series-skip"
                      className="min-h-11 flex-1 rounded-xl px-4 text-sm font-bold text-[var(--theme-text-muted)] border border-[var(--theme-border)] hover:bg-[var(--theme-bg-hover)] transition"
                    >
                      {skipLabel}
                    </button>
                  )}
                </div>
              </div>
            )}

            {preview.data && preview.data.scope.status !== 'unavailable' && (
              <div className="space-y-3">
                {commit.isSuccess && (() => {
                  const saved = commit.data.confirmed_issue_ids.length
                  const unchanged = commit.data.already_confirmed_issue_ids.length
                  const review = commit.data.needs_review_issue_ids.length
                  const refused = commit.data.refused_rows ?? []
                  const withoutCover = (commit.data.cover_outcomes ?? []).filter(
                    (outcome) => outcome.status === 'unresolved',
                  )
                  const coverReasons = uniqueReasonLabels(
                    withoutCover.map((outcome) => outcome.reason_code),
                    COVER_REASON_LABEL,
                    'the provider returned no usable cover',
                  )
                  const refusedReasons = uniqueReasonLabels(
                    refused.map((row) => row.reason_code),
                    REFUSED_REASON_LABEL,
                    'the row could not be applied',
                  )
                  return (
                    <p
                      role="status"
                      data-testid="queue-map-series-outcome"
                      className="rounded-lg border border-[var(--theme-primary-action)]/40 bg-[var(--theme-bg-panel)]/40 p-3 text-sm text-[var(--theme-text-primary)]"
                    >
                      {saved} {saved === 1 ? 'issue' : 'issues'}{' '}
                      {includesMetadataRefresh ? 'updated from' : 'mapped to'}{' '}
                      {selectedSeries.name}.
                      {review > 0 &&
                        ` ${review} still need${review === 1 ? 's' : ''} review.`}
                      {unchanged > 0 &&
                        ` ${unchanged} already linked and left unchanged.`}
                      {withoutCover.length > 0 &&
                        ` ${withoutCover.length} saved without a cover (${coverReasons.join('; ')}).`}
                      {refused.length > 0 &&
                        ` ${refused.length} not applied (${refusedReasons.join('; ')}).`}
                    </p>
                  )
                })()}

                {commitMessage && (
                  <p
                    role="alert"
                    className="rounded-lg bg-[var(--theme-error)]/20 border-[var(--theme-error)]/40 p-3 text-sm text-[var(--theme-text-primary)]"
                  >
                    {commitMessage}
                  </p>
                )}

                {approvableRows.length === 0 && !commit.isSuccess && (
                  <p className="rounded-lg bg-[var(--theme-bg-panel)]/40 border border-[var(--theme-border)]/50 p-3 text-sm text-[var(--theme-text-muted)]">
                    {preview.data.counts.already_confirmed > 0
                      ? `${preview.data.counts.already_confirmed} ${preview.data.counts.already_confirmed === 1 ? 'issue already links' : 'issues already link'} to this volume. Remaining rows need individual review or a different volume.`
                      : 'No exact matches for your issues in this volume. Ambiguous and special rows are never mapped automatically.'}
                  </p>
                )}

                <ul className="space-y-2 max-h-72 overflow-y-auto overscroll-contain">
                  {ownedRows.map((row) => {
                    const isApprovable = approvableRows.some(
                      (candidate) => candidate.row_id === row.row_id,
                    )
                    const checkboxId = `queue-map-series-${row.row_id}`
                    return (
                      <li
                        key={row.row_id}
                        data-testid="queue-map-series-row"
                        data-classification={row.classification}
                        className="flex items-center gap-3 rounded-xl bg-[var(--theme-bg-panel)]/50 border border-[var(--theme-border)]/50 p-3"
                      >
                        {isApprovable && !commit.isSuccess ? (
                          <input
                            id={checkboxId}
                            type="checkbox"
                            className="h-5 w-5 shrink-0 accent-[var(--theme-warning)]"
                            checked={selectedRowIds.includes(row.row_id)}
                            onChange={(event) => toggleRow(row.row_id, event.target.checked)}
                          />
                        ) : (
                          <span aria-hidden="true" className="h-5 w-5 shrink-0" />
                        )}
                        <label
                          htmlFor={isApprovable && !commit.isSuccess ? checkboxId : undefined}
                          className="min-w-0 flex-1 text-sm text-[var(--theme-text-primary)]"
                        >
                          <span className="font-bold">{issueNumberLabel(row)}</span>
                          {row.title ? <span className="text-[var(--theme-text-muted)]"> {row.title}</span> : null}
                        </label>
                        <span
                          className={`shrink-0 rounded-full border px-2 py-0.5 text-[10px] font-black uppercase tracking-wider ${STATUS_ACCENT_CLASS[row.classification]}`}
                        >
                          {row.metadata_refresh_required ? 'Missing details' : STATUS_LABEL[row.classification]}
                        </span>
                      </li>
                    )
                  })}
                </ul>

                {providerInventoryCount > 0 && (
                  <p
                    className="text-xs text-[var(--theme-text-dim)]"
                    data-testid="queue-map-series-provider-inventory"
                  >
                    {providerInventoryCount} other{' '}
                    {providerInventoryCount === 1 ? 'issue is' : 'issues are'} in this volume but
                    not in your library.
                  </p>
                )}

                <div className="flex flex-col gap-2 sm:flex-row">
                  <button
                    type="button"
                    onClick={onClose}
                    disabled={commit.isPending}
                    data-testid="queue-map-series-dismiss"
                    className="min-h-11 flex-1 rounded-xl px-4 text-sm font-bold text-[var(--theme-text-primary)] bg-[var(--theme-bg-panel)]/60 border border-[var(--theme-border)]/50 hover:bg-[var(--theme-bg-hover)] transition disabled:opacity-50"
                  >
                    {commit.isSuccess ? 'Done' : 'Cancel'}
                  </button>
                  {canAdvance && !commit.isSuccess && (
                    <button
                      type="button"
                      onClick={handleSkip}
                      disabled={commit.isPending}
                      data-testid="queue-map-series-skip"
                      className="min-h-11 flex-1 rounded-xl px-4 text-sm font-bold text-[var(--theme-text-muted)] border border-[var(--theme-border)] hover:bg-[var(--theme-bg-hover)] transition disabled:opacity-50"
                    >
                      {skipLabel}
                    </button>
                  )}
                  {!commit.isSuccess && (
                    <button
                      type="button"
                      onClick={approveSelected}
                      disabled={commit.isPending || selectedRowIds.length === 0}
                      data-testid="queue-map-series-approve"
                      className="min-h-11 flex-1 rounded-xl px-4 text-sm font-bold text-[var(--theme-primary-action-text)] bg-[var(--theme-primary-action)] hover:bg-[var(--theme-primary-action-hover)] transition disabled:opacity-50"
                    >
                      {commit.isPending
                        ? 'Mapping...'
                        : `${includesMetadataRefresh ? 'Update' : 'Map'} ${selectedRowIds.length} ${selectedRowIds.length === 1 ? 'issue' : 'issues'}`}
                    </button>
                  )}
                </div>
              </div>
            )}
          </div>
        )}
      </div>
    </Modal>
  )
}
