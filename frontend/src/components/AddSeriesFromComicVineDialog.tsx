import { useState, useCallback, useRef, useEffect } from 'react'
import { useQuery } from '@tanstack/react-query'
import Modal from './Modal'
import { comicVineApi } from '../services/api-comicvine'
import type {
  ComicVineSeriesImportStatus,
  ComicVineSeriesResult,
  ComicVineSeriesSearchResponse,
  ComicVineImportSeriesPayload,
  ComicVineImportSeriesResult,
} from '../services/api-comicvine'
import ImageWithLoading from './ImageWithLoading'
import { coverUrlForDisplay } from '../utils/coverImageSource'
// Declared before the query-effect and error-helper imports so main's concurrent
// #3854 series-status imports stay in a separate hunk and merge cleanly (#3872).
import { LatestRequestGuard, type LoadPhase } from '../utils/latestRequest'
import { useToast } from '../contexts/useToast'
import { queryClient } from '../query/queryClient'
import { invalidateAfterQueueMutation, invalidateComicVineImportStatus } from '../query/cacheEffects'
import { getApiErrorDetail, getApiErrorStatus } from '../utils/apiError'
import { formatIssueCount } from '../utils/formatIssueCount'
import { queryKeys } from '../query/queryKeys'

interface AddSeriesFromComicVineDialogProps {
  isOpen: boolean
  onClose: () => void
  onAdded: (threadId: number) => void
}

type DialogStep = 'search' | 'select-series' | 'confirm'

/** The provider page currently listed under the search box. */
interface SeriesPagination {
  offset: number
  limit: number
  hasMore: boolean
  nextOffset: number | null
}

/** One provider search, identified well enough to repeat it exactly after a failure. */
interface SeriesSearch {
  query: string
  offset: number
  append: boolean
}

const SEARCH_PAGE_SIZE = 10
const SEARCH_DEBOUNCE_MS = 350

const EMPTY_PAGINATION: SeriesPagination = {
  offset: 0,
  limit: SEARCH_PAGE_SIZE,
  hasMore: false,
  nextOffset: null,
}

const SEARCH_ERROR_MESSAGE = 'Failed to search ComicVine. Please try again.'
const INVALID_RESPONSE_MESSAGE = 'Invalid response from ComicVine. Please try again.'

function seriesMetaParts(series: ComicVineSeriesResult): string[] {
  return [
    series.publisher,
    series.start_year ? `${series.start_year}` : null,
    series.issue_count ? formatIssueCount(series.issue_count) : null,
  ].filter((part): part is string => part !== null)
}

function seriesMetaText(series: ComicVineSeriesResult): string {
  return seriesMetaParts(series).join(' · ')
}

function seriesAccessibleName(series: ComicVineSeriesResult): string {
  const parts = seriesMetaParts(series)
  return parts.length > 0 ? `${series.name} - ${parts.join(', ')}` : series.name
}

function mergeSeriesResults(
  previous: ComicVineSeriesResult[],
  incoming: ComicVineSeriesResult[],
): ComicVineSeriesResult[] {
  const seen = new Set(previous.map((series) => series.comicvine_volume_id))
  const merged = previous.slice()
  for (const series of incoming) {
    if (!seen.has(series.comicvine_volume_id)) {
      seen.add(series.comicvine_volume_id)
      merged.push(series)
    }
  }
  return merged
}

function paginationFromResponse(response: {
  offset: number
  limit: number
  has_more: boolean
  next_offset: number | null
}): SeriesPagination {
  return {
    offset: response.offset || 0,
    limit: response.limit || SEARCH_PAGE_SIZE,
    hasMore: response.has_more || false,
    nextOffset: response.next_offset || null,
  }
}

/** A completed import, whether the client heard the response or recovered it. */
interface ImportOutcome {
  threadId: number
  seriesName: string
  /** Issues now tracked by the series, or null when the server did not say. */
  issuesAdopted: number | null
  /** False when the add reused an existing series instead of creating one. */
  threadCreated: boolean
}

/**
 * Describe a completed import.
 *
 * A recovered import learned its issue count from the status endpoint, which
 * reports the server's tracked count rather than how many rows this particular
 * request adopted, so a null count drops the parenthetical instead of
 * inventing "0 issues".
 *
 * `result` is the import response, which only a completed import has. A
 * zero-adopted retry against an existing series is only genuinely "already up
 * to date" when every issue was reused; the per-issue outcomes say whether
 * conflicts or failures left issues still missing, and claiming completeness
 * over those would send the user away from work that is not done (#3854).
 */
function importSuccessMessage({ seriesName, issuesAdopted, threadCreated }: ImportOutcome, result?: ComicVineImportSeriesResult): string {
  if (issuesAdopted === null) {
    return `Added "${seriesName}" to ComicPile`
  }
  if (!threadCreated && issuesAdopted === 0) {
    // Zero adopted is not proof of completeness: a reused issue reports the
    // same count whether it was cleanly skipped, conflicted, or failed.
    if (result && result.issues_conflict > 0) {
      return `"${seriesName}" imported with ${result.issues_conflict} conflicts - check your queue for details`
    }
    const hasErrors = result?.issue_results?.some((issue) => issue.outcome === 'error') ?? false
    if (hasErrors) {
      return `"${seriesName}" imported but some issues couldn't be added - check your queue for details`
    }
    return `"${seriesName}" is already up to date`
  }
  return threadCreated
    ? `Added "${seriesName}" to ComicPile (${formatIssueCount(issuesAdopted)})`
    : `Added ${issuesAdopted} more ${issuesAdopted === 1 ? 'issue' : 'issues'} to "${seriesName}"`
}

/**
 * Ask the server whether one ComicVine volume actually reached the queue.
 *
 * Returns null both when the volume is not imported and when the check itself
 * fails: either way the client cannot prove the import failed.
 */
async function readCommittedImport(volumeId: number): Promise<ComicVineSeriesImportStatus | null> {
  try {
    const status = await comicVineApi.getSeriesImportStatus(volumeId)
    return status?.imported ? status : null
  } catch {
    return null
  }
}

/** True for a failure the server never answered, so its outcome is unknown. */
function hasUnknownOutcome(error: unknown): boolean {
  return error instanceof Error && getApiErrorStatus(error) === null
}

export default function AddSeriesFromComicVineDialog({
  isOpen,
  onClose,
  onAdded,
}: AddSeriesFromComicVineDialogProps) {
  const { showToast } = useToast()

  const [step, setStep] = useState<DialogStep>('search')
  const [query, setQuery] = useState('')
  const [seriesResults, setSeriesResults] = useState<ComicVineSeriesResult[]>([])
  const [selectedSeries, setSelectedSeries] = useState<ComicVineSeriesResult | null>(null)
  const [pagination, setPagination] = useState<SeriesPagination>(EMPTY_PAGINATION)
  const [searchPhase, setSearchPhase] = useState<LoadPhase>('idle')
  const [isAdding, setIsAdding] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [unknownOutcome, setUnknownOutcome] = useState<string | null>(null)
  // Keep the draft as text so a fractional or negative entry can be reported
  // instead of silently truncated/clamped (#3451). The API only accepts whole
  // counts from 0 through the selected volume's issue count.
  const [alreadyReadInput, setAlreadyReadInput] = useState('0')
  const inputRef = useRef<HTMLInputElement>(null)
  const debounceRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  // Only the newest provider search may repaint the result list, so every keystroke,
  // every step change, and every dialog reset abandons the outstanding request first
  // instead of waiting for a network round trip to notice the reader moved on (#3448).
  const requestsRef = useRef(new LatestRequestGuard())
  const searchingRef = useRef(false)
  const lastSearchRef = useRef<SeriesSearch | null>(null)

  const searchLoading = searchPhase === 'loading'

  useEffect(() => {
    const requests = requestsRef.current
    return () => {
      if (debounceRef.current) {
        clearTimeout(debounceRef.current)
        debounceRef.current = null
      }
      // Unmounting abandons every outstanding request, so a late response cannot repaint a
      // component the reader has already dismissed (#3448).
      requests.abandon()
    }
  }, [])

  useEffect(() => {
    // Dismissing the dialog cancels the debounce too, so a dismissed surface stops asking
    // the provider for a term the reader already walked away from. A timer that survived
    // into the next session would search for that term against a reset, empty dialog, which
    // is the same late-result defect the reopen reset below already guards (#3872).
    if (debounceRef.current) {
      clearTimeout(debounceRef.current)
      debounceRef.current = null
    }
    if (isOpen) {
      // Reopening abandons whatever the previous session asked for, so its late response
      // cannot repopulate a dialog the reader has already reset.
      requestsRef.current.abandon()
      searchingRef.current = false
      lastSearchRef.current = null
      setStep('search')
      setQuery('')
      setSeriesResults([])
      setSelectedSeries(null)
      setPagination(EMPTY_PAGINATION)
      setSearchPhase('idle')
      setError(null)
      setUnknownOutcome(null)
      setAlreadyReadInput('0')
    }
  }, [isOpen])

  /**
   * Ask the server whether the selected volume is already linked (#3854).
   *
   * `getSeriesImportStatus` is the same user-scoped answer the lost-response
   * recovery trusts, so the confirm copy can tell an existing series from a
   * fresh add without waiting on the paginated queue. An unreachable check
   * keeps the fresh-add copy; the import itself stays idempotent server-side,
   * so a stale "new series" fallback never creates a duplicate row.
   */
  const selectedVolumeId = selectedSeries?.comicvine_volume_id
  const { data: existingSeries } = useQuery({
    queryKey: selectedVolumeId != null ? queryKeys.comicVine.importStatus(selectedVolumeId) : [],
    queryFn: () => comicVineApi.getSeriesImportStatus(selectedVolumeId!),
    enabled: isOpen && step === 'confirm' && selectedVolumeId != null,
    // One read is enough: this only refines copy, and the import it describes
    // stays idempotent server-side either way, so retrying a failing endpoint
    // would add load without changing what the server does.
    retry: false,
    // The status endpoint answers for every volume; only an `imported` volume
    // means the confirm copy should say "already in your queue".
    select: (status) => (status?.imported ? status : null),
  })

  const handleSearch = useCallback(
    async (searchQuery: string, offset = 0, append = false) => {
      const trimmed = searchQuery.trim()
      if (!trimmed) {
        // An empty field is the idle state, not a failed search.
        requestsRef.current.abandon()
        searchingRef.current = false
        lastSearchRef.current = null
        setSeriesResults([])
        setPagination(EMPTY_PAGINATION)
        setSearchPhase('idle')
        setError(null)
        return
      }
      const requestId = requestsRef.current.begin()
      searchingRef.current = true
      lastSearchRef.current = { query: trimmed, offset, append }
      if (!append) {
        // A first page owns the whole list, so it replaces it outright. Enter and Retry both
        // reach this handler directly, and neither may leave the previous query's rows under
        // the new one's spinner (#3448).
        setSeriesResults([])
        setPagination(EMPTY_PAGINATION)
      }
      setSearchPhase('loading')
      setError(null)
      try {
        const response = await comicVineApi.searchSeries(trimmed, SEARCH_PAGE_SIZE, offset)
        if (!requestsRef.current.isCurrent(requestId)) return
        if (!response?.results) {
          setError(INVALID_RESPONSE_MESSAGE)
          // A first page that never arrived leaves nothing trustworthy to show; a failed
          // next page keeps the series the reader already has.
          setSeriesResults((previous) => (append ? previous : []))
          setSearchPhase('error')
          return
        }
        setSeriesResults((previous) =>
          append ? mergeSeriesResults(previous, response.results) : response.results,
        )
        setPagination(paginationFromResponse(response))
        setSearchPhase('ready')
      } catch {
        if (!requestsRef.current.isCurrent(requestId)) return
        setError(SEARCH_ERROR_MESSAGE)
        setSeriesResults((previous) => (append ? previous : []))
        setSearchPhase('error')
      } finally {
        if (requestsRef.current.isCurrent(requestId)) {
          searchingRef.current = false
        }
      }
    },
    [],
  )

  const handleQueryChange = useCallback(
    (value: string) => {
      setQuery(value)
      if (debounceRef.current) {
        clearTimeout(debounceRef.current)
        debounceRef.current = null
      }
      // Abandon the previous query the moment the box changes, before the debounce fires,
      // so a late response can never repaint results for a term the reader replaced or
      // deleted. Clearing the field counts as a change (#3448).
      requestsRef.current.abandon()
      searchingRef.current = false
      lastSearchRef.current = null
      setError(null)
      if (!value.trim()) {
        setSeriesResults([])
        setPagination(EMPTY_PAGINATION)
        setSearchPhase('idle')
        return
      }
      // The previous query's rows belong to the previous query: they must not sit under the
      // new one's spinner, so the list clears as soon as the new query starts.
      setSeriesResults([])
      setPagination(EMPTY_PAGINATION)
      setSearchPhase('loading')
      debounceRef.current = setTimeout(() => {
        debounceRef.current = null
        void handleSearch(value)
      }, SEARCH_DEBOUNCE_MS)
    },
    [handleSearch],
  )

  const handleRetrySearch = () => {
    const failed = lastSearchRef.current
    if (!failed) return
    void handleSearch(failed.query, failed.offset, failed.append)
  }

  const handleLoadMore = useCallback(() => {
    if (!pagination.hasMore || pagination.nextOffset == null || searchingRef.current) return
    void handleSearch(query, pagination.nextOffset, true)
  }, [pagination, query, handleSearch])

  const handleSelectSeries = useCallback((series: ComicVineSeriesResult) => {
    setSelectedSeries(series)
    // Personal read progress belongs to one specific series. Selecting a
    // different run must not carry the previous volume's already-read count
    // into the new confirmation, where it would exceed the new issue count.
    setAlreadyReadInput('0')
    // The list the reader picked from is settled, so a paging failure stops here instead of
    // following them onto the confirmation, where no retry could act on it (#3448).
    requestsRef.current.abandon()
    searchingRef.current = false
    setError(null)
    setSearchPhase(seriesResults.length > 0 ? 'ready' : 'idle')
    setStep('confirm')
  }, [seriesResults.length])

  const handleBackToSearch = useCallback(() => {
    // Leaving the list abandons its outstanding request, so a late page cannot repaint
    // results the reader already walked away from (#3448).
    requestsRef.current.abandon()
    searchingRef.current = false
    // A failed import belongs to the step it happened on: the search screen has no action
    // that could retry it, so it must not follow the reader back (#3448).
    setError(null)
    setUnknownOutcome(null)
    setStep('search')
    setSelectedSeries(null)
    // stable dependencies: requestsRef (ref), setError/setUnknownOutcome/setStep/setSelectedSeries (useState)
  }, [])

  const finishAdd = useCallback(
    async (volumeId: number, outcome: ImportOutcome, result?: ComicVineImportSeriesResult) => {
      showToast(importSuccessMessage(outcome, result), 'success')
      await invalidateAfterQueueMutation(queryClient)
      // This import just changed what the server answers for this volume, so the
      // confirm step's cached "not imported" reply must not outlive it. Without
      // this, re-selecting the series in the same session promised a brand-new
      // series for one the user had just added (#3854).
      await invalidateComicVineImportStatus(queryClient, volumeId)
      onAdded(outcome.threadId)
      onClose()
    },
    [onAdded, onClose, showToast],
  )

  const maxAlreadyRead = selectedSeries?.issue_count ?? 0
  const trimmedAlreadyRead = alreadyReadInput.trim()
  // An untouched/cleared field means "no prior reading", not an invalid entry.
  const alreadyReadCount = trimmedAlreadyRead === '' ? 0 : Number(trimmedAlreadyRead)
  const alreadyReadIsInteger = /^\d+$/.test(trimmedAlreadyRead || '0')
  const alreadyReadIsValid =
    alreadyReadIsInteger && alreadyReadCount >= 0 && alreadyReadCount <= maxAlreadyRead

  const handleAdd = useCallback(async () => {
    if (!selectedSeries || !alreadyReadIsValid) return
    const volumeId = selectedSeries.comicvine_volume_id
    const seriesName = selectedSeries.name
    setIsAdding(true)
    setError(null)
    setUnknownOutcome(null)
    try {
      const payload: ComicVineImportSeriesPayload = {
        comicvine_volume_id: volumeId,
        already_read_count: alreadyReadCount,
      }
      const result = await comicVineApi.importSeries(payload)
      await finishAdd(
        volumeId,
        {
          threadId: result.thread_id,
          seriesName: result.series_name,
          issuesAdopted: result.issues_adopted,
          threadCreated: result.thread_created,
        },
        result,
      )
    } catch (err: unknown) {
      // An import that outlives the client budget keeps running server-side and
      // commits after the client gives up, so a request the server never
      // answered proves nothing (#3445). Ask the server what actually happened
      // before reporting an error the user would answer with a duplicate retry.
      if (hasUnknownOutcome(err)) {
        const committed = await readCommittedImport(volumeId)
        if (committed?.thread_id != null) {
          await finishAdd(
            volumeId,
            {
              threadId: committed.thread_id,
              seriesName: committed.series_name ?? seriesName,
              issuesAdopted: committed.issue_count,
              threadCreated: true,
            },
            undefined,
          )
          return
        }
        // Nothing is committed yet, but the import may still be in flight, so
        // refresh the queue to show the real state and say the outcome is
        // unknown rather than claiming a failure that invites a retry.
        await invalidateAfterQueueMutation(queryClient)
        setUnknownOutcome(
          `We couldn't confirm whether "${seriesName}" was added — the connection dropped before ComicVine finished importing. Your queue has been refreshed; check it before adding again.`,
        )
        return
      }
      setError(err instanceof Error ? getApiErrorDetail(err) : 'Failed to add series from ComicVine')
    } finally {
      setIsAdding(false)
    }
  }, [alreadyReadCount, alreadyReadIsValid, finishAdd, selectedSeries])

  const handleKeyDown = useCallback(
    (e: React.KeyboardEvent) => {
      if (e.key === 'Enter' && step === 'search' && query.trim()) {
        if (debounceRef.current) {
          clearTimeout(debounceRef.current)
          debounceRef.current = null
        }
        void handleSearch(query)
      }
    },
    [step, query, handleSearch],
  )

  const showSearchRetry = error !== null && step === 'search' && searchPhase === 'error'
  const showResults = seriesResults.length > 0
  const showIdleHint = searchPhase === 'idle' && !query.trim() && !showResults

  return (
    <Modal
      isOpen={isOpen}
      title="Add Series from ComicVine"
      onClose={onClose}
      size="large"
    >
      <div className="space-y-4">
        {(error || unknownOutcome) && (
          <div
            role="alert"
            className={
              unknownOutcome
                ? 'p-3 rounded-lg bg-[var(--theme-comic-accent)]/10 border border-[var(--theme-comic-accent)]/30 text-sm text-[var(--theme-comic-accent)]'
                : 'p-3 rounded-lg bg-[var(--theme-error)]/30 border border-[var(--theme-error)]/40 text-sm text-[var(--theme-error)]'
            }
          >
            {unknownOutcome ?? error}
            {showSearchRetry && (
              <button
                type="button"
                onClick={handleRetrySearch}
                data-testid="add-series-comicvine-retry"
                className="mt-2 min-h-11 px-4 rounded-lg text-sm font-bold text-[var(--theme-primary-action-text)] bg-[var(--theme-primary-action)] border border-[var(--theme-primary-action)] hover:bg-[var(--theme-primary-action-hover)] hover:border-[var(--theme-primary-action-hover)] transition"
              >
                Retry
              </button>
            )}
          </div>
        )}

        {step === 'search' && (
          <>
            <p className="text-sm text-[var(--theme-text-muted)]">
              Search for a ComicVine series to add to your queue.
            </p>
            <div className="relative">
              <input
                ref={inputRef}
                type="text"
                value={query}
                onChange={(e) => handleQueryChange(e.target.value)}
                onKeyDown={handleKeyDown}
                placeholder="Search series title (e.g., Batman, Saga, One Piece)"
                className="w-full min-h-11 rounded-xl px-4 pr-10 text-sm text-[var(--theme-text-primary)] bg-[var(--theme-bg-panel)] border border-[var(--theme-border)] focus:border-[var(--theme-comic-accent)] focus:ring-1 focus:ring-[var(--theme-focus-ring)] outline-none transition"
              />
              {searchLoading && (
                <div className="absolute right-3 top-1/2 -translate-y-1/2">
                  <div className="w-4 h-4 border-2 border-[var(--theme-comic-accent)]/30 border-t-[var(--theme-comic-accent)] rounded-full animate-spin" />
                </div>
              )}
            </div>
            {showResults && (
              <div className="space-y-2 max-h-96 overflow-y-auto overscroll-contain">
                {seriesResults.map((series) => (
                  <button
                    key={series.comicvine_volume_id}
                    type="button"
                    onClick={() => handleSelectSeries(series)}
                    aria-label={seriesAccessibleName(series)}
                    className="w-full text-left p-3 rounded-xl bg-[var(--theme-bg-panel)]/50 border border-[var(--theme-border)]/50 hover:border-[var(--theme-comic-accent)]/50 hover:bg-[var(--theme-bg-hover)] transition group"
                  >
                    <div className="flex items-start gap-3">
                      {series.image_url && (
                        <ImageWithLoading
                          src={coverUrlForDisplay(series.image_url, 'compact') ?? ''}
                          alt=""
                          className="w-10 h-14 object-cover rounded-lg shrink-0"
                        />
                      )}
                      <div className="min-w-0 flex-1">
                        <p className="text-sm font-bold text-[var(--theme-text-primary)] group-hover:text-[var(--theme-comic-accent)] transition truncate">
                          {series.name}
                        </p>
                        <p className="text-sm font-medium text-[var(--theme-text-primary)]">
                          {seriesMetaText(series)}
                        </p>
                      </div>
                    </div>
                  </button>
                ))}
                {pagination.hasMore && pagination.nextOffset !== null && (
                  <button
                    type="button"
                    onClick={handleLoadMore}
                    disabled={searchLoading}
                    className="w-full min-h-11 rounded-xl px-4 text-sm font-bold text-[var(--theme-text-primary)] bg-[var(--theme-bg-panel)]/50 border border-[var(--theme-border)]/50 hover:border-[var(--theme-comic-accent)]/50 hover:bg-[var(--theme-bg-hover)] transition disabled:opacity-50"
                  >
                    {searchLoading ? 'Loading...' : 'Load more'}
                  </button>
                )}
              </div>
            )}
            {showIdleHint && (
              <p className="text-sm text-[var(--theme-text-muted)] text-center py-4">
                Type a series name to search ComicVine
              </p>
            )}
            {searchPhase === 'ready' && !showResults && query.trim() && (
              <p className="text-sm text-[var(--theme-text-primary)] text-center py-4">
                No series found. Try a different search term.
              </p>
            )}
          </>
        )}

        {step === 'confirm' && selectedSeries && (
          <>
            <button
              type="button"
              onClick={handleBackToSearch}
              className="text-sm text-[var(--theme-comic-accent)] hover:text-[var(--theme-comic-accent)] font-bold"
            >
              ← Back to search
            </button>
            <div className="p-4 rounded-xl bg-[var(--theme-bg-panel)]/50 border border-[var(--theme-border)]/50 space-y-3" data-testid="add-series-confirm-card">
              <h4 className="text-sm font-bold text-[var(--theme-text-primary)]">Selected series</h4>
              <div className="flex items-start gap-3">
                {selectedSeries.image_url && (
                  <ImageWithLoading
                    src={coverUrlForDisplay(selectedSeries.image_url, 'standard') ?? ''}
                    alt=""
                    className="w-16 h-22 object-cover rounded-lg shrink-0"
                  />
                )}
                <div className="min-w-0">
                  <p className="text-sm font-bold text-[var(--theme-text-primary)]">{selectedSeries.name}</p>
                  <p className="text-sm text-[var(--theme-text-primary)]">
                    {seriesMetaText(selectedSeries)}
                  </p>
                </div>
              </div>
              <p className="text-xs text-[var(--theme-text-muted)]">
                {existingSeries
                  ? `"${existingSeries.series_name ?? selectedSeries.name}" is already in your queue. Adding it again will not create a new series or duplicate issues — only missing issues are added to the existing series.`
                  : `This will create a new series in your queue with ${selectedSeries.issue_count == null ? 'all issues' : formatIssueCount(selectedSeries.issue_count)} from the ComicVine volume.`}
              </p>
            </div>
            {maxAlreadyRead > 0 && (
              <div className="space-y-2">
                <label
                  htmlFor="already-read-count"
                  className="block text-sm font-medium text-[var(--theme-text-primary)] mb-1.5"
                >
                  Issues already read (optional)
                </label>
                <input
                  id="already-read-count"
                  type="number"
                  min="0"
                  max={maxAlreadyRead}
                  step="1"
                  inputMode="numeric"
                  value={alreadyReadInput}
                  onChange={(e) => setAlreadyReadInput(e.target.value)}
                  aria-invalid={!alreadyReadIsValid}
                  aria-describedby={
                    alreadyReadIsValid ? 'already-read-hint' : 'already-read-error'
                  }
                  className="w-full min-h-11 rounded-xl px-4 text-sm text-[var(--theme-text-primary)] bg-[var(--theme-bg-panel)] border border-[var(--theme-border)] focus:border-[var(--theme-comic-accent)] focus:ring-1 focus:ring-[var(--theme-focus-ring)] outline-none transition"
                />
                {alreadyReadIsValid ? (
                  <p id="already-read-hint" className="text-xs text-[var(--theme-text-muted)]">
                    {alreadyReadCount > 0
                      ? `First ${alreadyReadCount} of ${formatIssueCount(maxAlreadyRead)} will be marked as read`
                      : `Enter how many issues you've already read from the start of the series (max ${formatIssueCount(maxAlreadyRead)})`}
                  </p>
                ) : (
                  <p
                    id="already-read-error"
                    role="alert"
                    className="text-xs text-[var(--theme-danger)]"
                  >
                    Enter a whole number from 0 to {maxAlreadyRead}.
                  </p>
                )}
              </div>
            )}
            <button
              type="button"
              onClick={handleAdd}
              disabled={isAdding || !alreadyReadIsValid}
              className="w-full min-h-11 rounded-xl px-4 text-sm font-bold text-[var(--theme-primary-action-text)] bg-[var(--theme-primary-action)] hover:bg-[var(--theme-primary-action-hover)] transition disabled:opacity-50"
            >
              {isAdding ? 'Adding...' : 'Add Series to ComicPile'}
            </button>
          </>
        )}
      </div>
    </Modal>
  )
}