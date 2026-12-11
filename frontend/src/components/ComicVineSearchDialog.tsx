import { useCallback, useEffect, useRef, useState } from 'react'
import Modal from './Modal'
import { comicVineApi } from '../services/api-comicvine'
import type {
  ComicVineSeriesResult,
  ComicVineIssueCandidate,
  ComicVineResolveResponse,
  ComicVineResolvedIssue,
  ComicVineVolumeCandidate,
} from '../services/api-comicvine'
import ImageWithLoading from './ImageWithLoading'
import SiblingSeriesMappingOffer from './SiblingSeriesMappingOffer'
import { LatestRequestGuard, type LoadPhase, type RequestTicket } from '../utils/latestRequest'
import {
  EMPTY_PAGINATION,
  ISSUES_ERROR_MESSAGE,
  SEARCH_ERROR_MESSAGE,
  SEARCH_PAGE_SIZE,
  isComicVineUrlLike,
  paginationFromResponse,
  seriesAccessibleName,
  seriesMetaText,
  stripParenthesizedYears,
  type SeriesPagination,
} from '../utils/comicVineSeriesSearch'

interface ComicVineSearchDialogProps {
  isOpen: boolean
  issueId: number | null
  threadId?: number | null
  threadTitle: string
  issueNumber: string | null
  issueNumberAlias?: string | null
  providerIssueNumber?: string | null
  mode?: 'confirm' | 'replace'
  onClose: () => void
  onConfirmed: (selected?: ComicVineIssueCandidate | null) => void | Promise<void>
  onSiblingsMapped?: (confirmedIssueIds: number[]) => void
}

type DialogStep = 'search' | 'select-issue' | 'confirm' | 'complete' | 'siblings'

/**
 * Lifecycle of one async surface inside the dialog (#3448).
 *
 * The search step and the issue step each own exactly one of these phases at a time, so the
 * screen can be in exactly one of loading / results / empty / error. A phase is resolved only
 * by the request that is still current, which keeps out-of-order responses from flipping the
 * screen back to a state the reader already left. The type itself is shared with the Queue
 * "Add from ComicVine" dialog so both surfaces cannot drift apart.
 */

/** The provider volume a confirmed correction can license sibling scope for (#3159). */
interface SiblingScope {
  provider: string
  providerSeriesExternalId: string
  seriesLabel: string
}

export default function ComicVineSearchDialog({
  isOpen,
  issueId,
  threadId,
  threadTitle,
  issueNumber,
  issueNumberAlias,
  providerIssueNumber,
  mode = 'confirm',
  onClose,
  onConfirmed,
  onSiblingsMapped,
}: ComicVineSearchDialogProps) {
  const [step, setStep] = useState<DialogStep>('search')
  const [query, setQuery] = useState(threadTitle)
  const [seriesResults, setSeriesResults] = useState<ComicVineVolumeCandidate[]>([])
  const [selectedSeries, setSelectedSeries] = useState<ComicVineVolumeCandidate | null>(null)
  const [searchReason, setSearchReason] = useState<string | null>(null)
  const [searchNextSteps, setSearchNextSteps] = useState<string[]>([])
  const [searchSummary, setSearchSummary] = useState<{ saved: number; unchanged: number; unresolved: number; conflict: number } | null>(null)
  const [issueCandidates, setIssueCandidates] = useState<ComicVineIssueCandidate[]>([])
  const [selectedIssue, setSelectedIssue] = useState<ComicVineIssueCandidate | null>(null)
  const [directIssue, setDirectIssue] = useState<ComicVineResolvedIssue | null>(null)
  const [pagination, setPagination] = useState<SeriesPagination>(EMPTY_PAGINATION)
  const [searchPhase, setSearchPhase] = useState<LoadPhase>('idle')
  const [issuesPhase, setIssuesPhase] = useState<LoadPhase>('idle')
  const [isConfirming, setIsConfirming] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [siblingScope, setSiblingScope] = useState<SiblingScope | null>(null)
  const inputRef = useRef<HTMLInputElement>(null)
  const debounceRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  const alias = issueNumberAlias?.trim()
  const providerNum = providerIssueNumber?.trim()
  const showAlias = alias && issueNumber && alias.toLowerCase() !== issueNumber.toLowerCase()
  const showProvider = providerNum && issueNumber && providerNum.toLowerCase() !== issueNumber.toLowerCase() && (!showAlias || providerNum.toLowerCase() !== alias!.toLowerCase())
  const targetIssueLabel = issueNumber
    ? `#${issueNumber}${showAlias ? ` (${alias})` : ''}${showProvider ? ` [CV #${providerNum}]` : ''}`
    : ''
  const requestsRef = useRef(new LatestRequestGuard())
  const searchingRef = useRef(false)

  const searchLoading = searchPhase === 'loading'
  const issuesLoading = issuesPhase === 'loading'

  useEffect(() => {
    const requests = requestsRef.current
    return () => {
      if (debounceRef.current) {
        clearTimeout(debounceRef.current)
        debounceRef.current = null
      }
      // Closing the dialog abandons every outstanding request, so a late response cannot
      // repaint a component the reader has already dismissed (#3448).
      requests.abandon()
    }
  }, [])

  useEffect(() => {
    // Dismissing the dialog cancels the debounce too, so a dismissed surface stops asking
    // the provider for a term the reader already walked away from. The Queue "Add from
    // ComicVine" dialog cancels on the same transition, so the two cannot drift (#3872).
    if (debounceRef.current) {
      clearTimeout(debounceRef.current)
      debounceRef.current = null
    }
    if (isOpen && threadTitle) {
      setQuery(stripParenthesizedYears(threadTitle))
    }
    if (isOpen) {
      // Resetting the dialog context abandons whatever request is in flight, so its late
      // response cannot repaint a dialog that has already moved on to different state (#3448).
      requestsRef.current.abandon()
      searchingRef.current = false
      setStep('search')
      setSeriesResults([])
      setSelectedSeries(null)
      setIssueCandidates([])
      setSelectedIssue(null)
      setDirectIssue(null)
      setPagination(EMPTY_PAGINATION)
      setSearchPhase('idle')
      setIssuesPhase('idle')
      setError(null)
      setSiblingScope(null)
      setSearchReason(null)
      setSearchNextSteps([])
      setSearchSummary(null)
    }
  }, [isOpen, threadTitle])

  const hasAutoSearchedRef = useRef(false)

  const handlePlainSearch = useCallback(
    async (searchQuery: string, offset = 0, append = false) => {
      const requestId = requestsRef.current.begin()
      searchingRef.current = true
      setSearchPhase('loading')
      setError(null)
      if (!append) {
        setSeriesResults([])
        setPagination(EMPTY_PAGINATION)
        setSearchReason(null)
        setSearchNextSteps([])
        setSearchSummary(null)
      }
      try {
        const response = (issueId && threadId)
          ? await comicVineApi.explainableSearchSeries(searchQuery, SEARCH_PAGE_SIZE, offset, threadId ?? undefined, issueId ?? undefined)
          : await comicVineApi.searchSeries(searchQuery, SEARCH_PAGE_SIZE, offset)
        if (!requestsRef.current.isCurrent(requestId)) return
        const results: ComicVineVolumeCandidate[] =
          'candidates' in response
            ? response.candidates
            : response.results.map((r) => ({ ...r, score: 0, evidence: [] }))
        setSeriesResults((previous) => {
          if (!append) return results
          const seen = new Set(previous.map((s) => s.comicvine_volume_id))
          return [...previous, ...results.filter((s) => !seen.has(s.comicvine_volume_id))]
        })
        setPagination(paginationFromResponse(response as any))
        if ('reason' in response) {
          setSearchReason(response.reason ?? null)
          setSearchNextSteps(response.next_steps ?? [])
          setSearchSummary(response.summary ?? null)
        } else {
          setSearchReason(null)
          setSearchNextSteps([])
          setSearchSummary(null)
        }
        setSearchPhase('ready')
      } catch {
        if (!requestsRef.current.isCurrent(requestId)) return
        setError(SEARCH_ERROR_MESSAGE)
        setSeriesResults([])
        setPagination(EMPTY_PAGINATION)
        setSearchReason(null)
        setSearchNextSteps([])
        setSearchSummary(null)
        setSearchPhase('error')
      } finally {
        if (requestsRef.current.isCurrent(requestId)) {
          searchingRef.current = false
        }
      }
    },
    [issueId, threadId],
  )

  const handleDirectResolution = useCallback(
    (resolved: ComicVineResolveResponse) => {
      if (resolved.validation_error) {
        setSeriesResults([])
        setPagination(EMPTY_PAGINATION)
        setError(resolved.validation_error)
        setSearchPhase('error')
        return
      }
      if (resolved.kind === 'issue') {
        if (resolved.issue) {
          setDirectIssue(resolved.issue)
          setSelectedIssue(null)
          setSelectedSeries(null)
          setIssueCandidates([])
          setIssuesPhase('idle')
          setSearchPhase('ready')
          setStep('confirm')
          return
        } else {
          setError('Failed to resolve ComicVine issue. Please try again.')
          setSearchPhase('error')
          return
        }
      }
      if (resolved.kind === 'volume') {
        if (resolved.volume) {
          setDirectIssue(null)
          setSelectedIssue(null)
          setSelectedSeries({ ...resolved.volume, score: 1, evidence: [{ evidence_type: 'url', description: 'Pasted ComicVine volume URL resolved to this volume.' }] })
          setIssueCandidates(resolved.issues)
          setIssuesPhase('ready')
          // A pasted volume URL is not a text search, so the search step has no
          // results to show when the reader navigates back to it.
          setSearchPhase('idle')
          setStep('select-issue')
          if (issueNumber) {
            const normalizedIssueNumber = issueNumber.trim()
            const match = resolved.issues.find(
              (issue) => issue.issue_number?.trim() === normalizedIssueNumber,
            )
            if (match) {
              setSelectedIssue(match)
              setStep('confirm')
            }
          }
          return
        } else {
          setError('Failed to resolve ComicVine volume. Please try again.')
          setSearchPhase('error')
          return
        }
      }
      if (resolved.kind === 'search') {
        const remainingQuery = resolved.input.trim()
        if (remainingQuery) {
          void handlePlainSearch(remainingQuery)
        }
      }
    },
    [handlePlainSearch, issueNumber],
  )


  const handleSearch = useCallback(
    async (searchQuery: string, offset = 0, append = false) => {
      // The guard issues no ticket until begin(), so the initial 0 is never current and a
      // response can only be applied once this search owns the surface.
      let requestId: RequestTicket = 0
      try {
        if (!searchQuery.trim()) {
          requestsRef.current.abandon()
          setSeriesResults([])
          setPagination(EMPTY_PAGINATION)
          setSearchPhase('idle')
          setError(null)
          setSearchReason(null)
          setSearchNextSteps([])
          setSearchSummary(null)
          searchingRef.current = false
          return
        }
        requestId = requestsRef.current.begin()
        searchingRef.current = true
        if (!append) {
          // A first page owns the whole list, so it replaces it outright. Enter and Retry both
          // reach this handler directly, and neither may leave the previous query's rows under
          // the new one's spinner (#3448).
          setSeriesResults([])
          setPagination(EMPTY_PAGINATION)
        }
        // Enter and Retry reach here directly (bypassing handleQueryChange's debounce), so we
        // must set the loading phase here so the spinner shows while ComicVine answers.
        setSearchPhase('loading')
        setError(null)
        const trimmed = searchQuery.trim()
        if (isComicVineUrlLike(trimmed)) {
          const resolved = await comicVineApi.resolveIdentity(trimmed)
          if (!requestsRef.current.isCurrent(requestId)) {
            searchingRef.current = false
            return
          }
          handleDirectResolution(resolved)
          searchingRef.current = false
          return
        }
        const response = (issueId && threadId)
          ? await comicVineApi.explainableSearchSeries(trimmed, SEARCH_PAGE_SIZE, offset, threadId ?? undefined, issueId ?? undefined)
          : await comicVineApi.searchSeries(trimmed, SEARCH_PAGE_SIZE, offset)
        if (!requestsRef.current.isCurrent(requestId)) {
          searchingRef.current = false
          return
        }
        if (!append) {
          setSeriesResults([])
          setPagination(EMPTY_PAGINATION)
          setSearchReason(null)
          setSearchNextSteps([])
          setSearchSummary(null)
        }
        const results: ComicVineVolumeCandidate[] =
          'candidates' in response
            ? (response as any).candidates
            : (response as any).results.map((r: ComicVineSeriesResult) => ({ ...r, score: 0, evidence: [] }))
        setSeriesResults((previous) => {
          if (!append) return results
          const seen = new Set(previous.map((s) => s.comicvine_volume_id))
          return [...previous, ...results.filter((s) => !seen.has(s.comicvine_volume_id))]
        })
        setPagination(paginationFromResponse(response as any))
        if ('reason' in response) {
          setSearchReason((response as any).reason ?? null)
          setSearchNextSteps((response as any).next_steps ?? [])
          setSearchSummary((response as any).summary ?? null)
        } else {
          setSearchReason(null)
          setSearchNextSteps([])
          setSearchSummary(null)
        }
        setSearchPhase('ready')
      } catch {
        if (!requestsRef.current.isCurrent(requestId)) {
          searchingRef.current = false
          return
        }
        setError(SEARCH_ERROR_MESSAGE)
        setSeriesResults([])
        setPagination(EMPTY_PAGINATION)
        setSearchPhase('error')
      } finally {
        if (requestsRef.current.isCurrent(requestId)) {
          searchingRef.current = false
        }
      }
    },
    [handleDirectResolution, issueId, threadId],
  )

  useEffect(() => {
    if (isOpen && threadTitle.trim() && !hasAutoSearchedRef.current) {
      hasAutoSearchedRef.current = true
      void handleSearch(stripParenthesizedYears(threadTitle))
    }
    if (!isOpen) {
      hasAutoSearchedRef.current = false
    }
  }, [isOpen, threadTitle, handleSearch])

  const handleQueryChange = useCallback(
    (value: string) => {
      setQuery(value)
      if (debounceRef.current) clearTimeout(debounceRef.current)
      // Every query change abandons the previous query immediately, before the debounce
      // fires, so a late response can never repaint results the reader has already left
      // behind. Clearing the field counts as a change: an in-flight search for the abandoned
      // term must not repopulate results under an empty query (#3448).
      requestsRef.current.abandon()
      searchingRef.current = false
      if (!value.trim()) {
        setSeriesResults([])
        setPagination(EMPTY_PAGINATION)
        setSearchPhase('idle')
        setError(null)
        return
      }
      setSeriesResults([])
      setPagination(EMPTY_PAGINATION)
      setError(null)
      setSearchPhase('loading')
      debounceRef.current = setTimeout(() => {
        void handleSearch(value)
      }, 350)
    },
    [handleSearch],
  )

  const handleLoadMore = useCallback(() => {
    if (!pagination.hasMore || pagination.nextOffset == null || searchingRef.current) return
    void handleSearch(query, pagination.nextOffset, true)
  }, [pagination, query, handleSearch])

  const handleSelectSeries = useCallback(
    async (series: ComicVineVolumeCandidate | ComicVineSeriesResult) => {
      const candidate: ComicVineVolumeCandidate = 'score' in series
        ? (series as ComicVineVolumeCandidate)
        : { ...series, score: 0, evidence: [] }
      setSelectedSeries(candidate)
      setStep('select-issue')
      setIssuesPhase('loading')
      setIssueCandidates([])
      setError(null)
      // Selecting a series supersedes any in-flight search, so keep the search step
      // from being stuck on its loading phase when the reader navigates back.
      searchingRef.current = false
      setSearchPhase((phase) => (phase === 'loading' ? 'idle' : phase))
      const requestId = requestsRef.current.begin()
      try {
        const response = await comicVineApi.getSeriesIssues(series.comicvine_volume_id, series.name)
        if (!requestsRef.current.isCurrent(requestId)) return
        setIssueCandidates(response.issues)
        setIssuesPhase('ready')
        if (issueNumber) {
          const normalizedIssueNumber = issueNumber.trim()
          const match = response.issues.find(
            (issue) => issue.issue_number?.trim() === normalizedIssueNumber,
          )
          if (match) {
            setSelectedIssue(match)
            setStep('confirm')
          }
        }
      } catch {
        if (!requestsRef.current.isCurrent(requestId)) return
        setError(ISSUES_ERROR_MESSAGE)
        setIssueCandidates([])
        setIssuesPhase('error')
      }
    },
    [issueNumber],
  )

  const handleSelectIssue = useCallback((issue: ComicVineIssueCandidate) => {
    setDirectIssue(null)
    setSelectedIssue(issue)
    setStep('confirm')
  }, [])

  const handleConfirm = useCallback(async () => {
    const targetIssue = directIssue ?? selectedIssue
    if (!issueId || !targetIssue) return
    setIsConfirming(true)
    setError(null)
    try {
      if (mode === 'replace') {
        await comicVineApi.replaceIdentity(issueId, targetIssue.comicvine_issue_id)
      } else {
        await comicVineApi.confirmIdentity(issueId, targetIssue.comicvine_issue_id)
      }
    } catch {
      setError('Failed to confirm identity. Please try again.')
      setIsConfirming(false)
      return
    }

    // The exact issue is committed. Refresh the originating view before
    // showing completion so the confirmed identity and cover are already current
    // when the reader lands back on it. A refresh failure must never be reported
    // as a failed confirmation: the mapping itself succeeded.
    try {
      await onConfirmed(targetIssue)
    } catch {
      // The parent owns refresh-error presentation; the mapping is still real.
    }
    setIsConfirming(false)

    // Issue #6347/#6203: one comic's mapping is complete on its own. Always show
    // an explicit completion state; series/batch review is a separate opt-in and
    // never starts automatically (no preview/commit until requested).
    const volumeId = directIssue?.volume_id ?? selectedSeries?.comicvine_volume_id ?? null
    setSiblingScope(
      volumeId != null
        ? {
            provider: 'comicvine',
            providerSeriesExternalId: String(volumeId),
            seriesLabel: directIssue?.series_name ?? selectedSeries?.name ?? threadTitle,
          }
        : null,
    )
    setStep('complete')
  }, [issueId, directIssue, selectedIssue, mode, onConfirmed, selectedSeries, threadTitle])

  const handleRetry = useCallback(() => {
    if (step === 'select-issue' && selectedSeries) {
      void handleSelectSeries(selectedSeries)
      return
    }
    if (query.trim()) {
      void handleSearch(query)
    }
  }, [step, selectedSeries, query, handleSelectSeries, handleSearch])

  const handleDismissSiblings = useCallback(() => {
    setSiblingScope(null)
    onClose()
  }, [onClose])

  const handleStartSiblingReview = useCallback(() => {
    if (!siblingScope) return
    setStep('siblings')
  }, [siblingScope])

  const handleKeyDown = useCallback(
    (e: React.KeyboardEvent) => {
      if (e.key === 'Enter' && step === 'search' && query.trim()) {
        if (debounceRef.current) clearTimeout(debounceRef.current)
        void handleSearch(query)
      }
    },
    [step, query, handleSearch],
  )

  const confirmSeriesName = directIssue?.series_name ?? selectedSeries?.name ?? threadTitle
  const confirmIssue = directIssue ?? selectedIssue

  const showRetry =
    error !== null
    && ((step === 'search' && searchPhase === 'error')
      || (step === 'select-issue' && issuesPhase === 'error'))

  const dialogTitle =
    step === 'search'
      ? 'Find ComicVine Match'
      : step === 'select-issue'
        ? 'Select Issue'
        : step === 'complete'
          ? 'Mapping complete'
          : step === 'siblings'
            ? 'Map Sibling Issues'
            : 'Confirm Match'

  return (
    <Modal
      isOpen={isOpen}
      title={dialogTitle}
      onClose={onClose}
      size="large"
    >
      <div className="space-y-4">
        {error && (
          <div className="p-3 rounded-lg bg-[var(--theme-error)]/30 border border-[var(--theme-error)]/40 text-sm text-[var(--theme-error)] space-y-2" role="alert">
            <p>{error}</p>
            {showRetry && (
              <button
                type="button"
                onClick={handleRetry}
                data-testid="comicvine-retry"
                className="min-h-11 px-4 rounded-lg text-sm font-bold text-[var(--theme-text-primary)] bg-[var(--theme-bg-panel)] border border-[var(--theme-error)]/50 hover:bg-[var(--theme-bg-hover)] transition"
              >
                Retry
              </button>
            )}
          </div>
        )}

        {step === 'search' && (
          <>
            <p className="text-sm text-[var(--theme-text-muted)]">
              Search for the correct ComicVine series for{' '}
              <span className="font-bold text-[var(--theme-text-primary)]">
                {threadTitle}
                {targetIssueLabel ? ` ${targetIssueLabel}` : ''}
              </span>
            </p>
            <div className="relative">
              <input
                ref={inputRef}
                type="text"
                value={query}
                onChange={(e) => handleQueryChange(e.target.value)}
                onKeyDown={handleKeyDown}
                placeholder="Search series title or paste a ComicVine URL"
                className="w-full min-h-11 rounded-xl px-4 pr-10 text-sm text-[var(--theme-text-primary)] bg-[var(--theme-bg-panel)] border border-[var(--theme-border)] focus:border-[var(--theme-comic-accent)] focus:ring-1 focus:ring-[var(--theme-focus-ring)] outline-none transition"
              />
              {searchLoading && (
                <div className="absolute right-3 top-1/2 -translate-y-1/2">
                  <div className="w-4 h-4 border-2 border-[var(--theme-comic-accent)]/30 border-t-[var(--theme-comic-accent)] rounded-full animate-spin" />
                </div>
              )}
            </div>
            <p className="text-xs text-[var(--theme-text-dim)]" data-testid="comicvine-resolve-hint">
              You can also paste a ComicVine issue or volume URL (comicvine.gamespot.com) to skip searching.
            </p>
            {seriesResults.length > 0 && (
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
                          src={series.image_url}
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
                        {Array.isArray((series as any).evidence) && (series as any).evidence.length > 0 && (
                          <ul className="mt-1 space-y-0.5" data-testid={`cv-evidence-${series.comicvine_volume_id}`}>
                            {(series as any).evidence.map((ev: any, idx: number) => (
                              <li key={idx} className="text-xs text-[var(--theme-text-muted)]">
                                <span className="font-semibold">{ev.evidence_type}:</span> {ev.description}
                              </li>
                            ))}
                          </ul>
                        )}
                        {typeof (series as any).score === 'number' && (series as any).score > 0 && (
                          <p className="text-[11px] text-[var(--theme-text-dim)] mt-1">Match score: {(series as any).score.toFixed(2)}</p>
                        )}
                      </div>
                    </div>
                  </button>
                ))}
                {pagination.hasMore && pagination.nextOffset !== null && (
                  <button
                    type="button"
                    onClick={handleLoadMore}
                    disabled={searchLoading}
                    data-testid="comicvine-load-more"
                    className="w-full min-h-11 rounded-xl px-4 text-sm font-bold text-[var(--theme-text-primary)] bg-[var(--theme-bg-panel)]/50 border border-[var(--theme-border)]/50 hover:border-[var(--theme-comic-accent)]/50 hover:bg-[var(--theme-bg-hover)] transition disabled:opacity-50"
                  >
                    {searchLoading ? 'Loading...' : 'Load more'}
                  </button>
                )}
              </div>
            )}
            {!query.trim() && (
              <p className="text-sm text-[var(--theme-text-muted)] text-center py-4">
                Type a series name to search ComicVine
              </p>
            )}
            {query.trim() && seriesResults.length === 0 && searchPhase === 'idle' && (
              <p className="text-sm text-[var(--theme-text-muted)] text-center py-4">
                Search ComicVine for the correct series
              </p>
            )}
            {query.trim() && seriesResults.length === 0 && searchPhase === 'ready' && (
              <div className="text-sm text-[var(--theme-text-primary)] text-center py-4 space-y-2" data-testid="comicvine-no-match">
                <p>{searchReason || 'No series found. Try a different search term.'}</p>
                {searchNextSteps.length > 0 && (
                  <ul className="text-xs text-[var(--theme-text-muted)] space-y-1">
                    {searchNextSteps.map((step, i) => <li key={i}>{step}</li>)}
                  </ul>
                )}
                {searchSummary && (
                  <p className="text-xs text-[var(--theme-text-muted)]" data-testid="comicvine-search-summary">
                    Saved: {searchSummary.saved} · Unchanged: {searchSummary.unchanged} · Unresolved: {searchSummary.unresolved} · Conflict: {searchSummary.conflict}
                  </p>
                )}
              </div>
            )}
          </>
        )}

        {step === 'select-issue' && selectedSeries && (
          <>
            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={() => {
                  // Leaving the issue step abandons its outstanding request, so a late success
                  // cannot pull the reader onto the confirm step and a late failure cannot
                  // follow them back onto the search screen (#3448).
                  requestsRef.current.abandon()
                  searchingRef.current = false
                  setStep('search')
                  setSelectedSeries(null)
                  setIssueCandidates([])
                  setIssuesPhase('idle')
                  setError(null)
                  setSearchPhase(seriesResults.length > 0 ? 'ready' : 'idle')
                }}
                className="text-sm text-[var(--theme-comic-accent)] hover:text-[var(--theme-comic-accent)] font-bold"
              >
                ← Back to search
              </button>
              <span className="text-xs text-[var(--theme-text-dim)]">·</span>
              <span className="text-sm text-[var(--theme-text-primary)] truncate">
                {selectedSeries.name}
                {seriesMetaText(selectedSeries) && ` (${seriesMetaText(selectedSeries)})`}
              </span>
            </div>
            {issueNumber && (
              <p
                className="text-sm text-[var(--theme-text-primary)] bg-[var(--theme-bg-panel)]/40 border border-[var(--theme-border)]/40 rounded-lg px-3 py-2"
                data-testid="rematch-issue-context"
              >
                Looking for <span className="font-bold text-[var(--theme-text-primary)]">{targetIssueLabel}</span> — select the
                matching issue below to confirm.
              </p>
            )}
            {issuesLoading ? (
              <div className="flex justify-center py-8">
                <div className="w-5 h-5 border-2 border-[var(--theme-comic-accent)]/30 border-t-[var(--theme-comic-accent)] rounded-full animate-spin" />
              </div>
            ) : issueCandidates.length > 0 ? (
              <div className="space-y-2 max-h-96 overflow-y-auto overscroll-contain">
                {issueCandidates.map((issue) => (
                  <button
                    key={issue.comicvine_issue_id}
                    type="button"
                    onClick={() => handleSelectIssue(issue)}
                    className="w-full text-left p-3 rounded-xl bg-[var(--theme-bg-panel)]/50 border border-[var(--theme-border)]/50 hover:border-[var(--theme-comic-accent)]/50 hover:bg-[var(--theme-bg-hover)] transition group"
                  >
                    <div className="flex items-center gap-3">
                      {issue.image_url && (
                        <ImageWithLoading
                          src={issue.image_url}
                          alt=""
                          className="w-8 h-11 object-cover rounded shrink-0"
                        />
                      )}
                      <div className="min-w-0 flex-1">
                        <p className="text-sm font-bold text-[var(--theme-text-primary)] group-hover:text-[var(--theme-comic-accent)] transition">
                          {issue.issue_number ? `#${issue.issue_number}` : 'Unknown'}
                          {issue.name && <span className="font-normal text-[var(--theme-text-primary)] ml-2">{issue.name}</span>}
                        </p>
                        {issue.cover_date && (
                          <p className="text-xs text-[var(--theme-text-muted)]">{issue.cover_date}</p>
                        )}
                      </div>
                    </div>
                  </button>
                ))}
              </div>
            ) : issuesPhase === 'ready' ? (
              <p className="text-sm text-[var(--theme-text-muted)] text-center py-4">
                {issueNumber
                  ? `No match for ${targetIssueLabel} in this series.`
                  : 'No issues found in this series.'}
              </p>
            ) : null}
          </>
        )}

        {step === 'confirm' && confirmIssue && (
          <>
            <button
              type="button"
              onClick={() => {
                if (directIssue) {
                  setDirectIssue(null)
                  setStep('search')
                } else {
                  setStep('select-issue')
                  setSelectedIssue(null)
                }
              }}
              className="text-sm text-[var(--theme-comic-accent)] hover:text-[var(--theme-comic-accent)] font-bold"
            >
              {directIssue ? '← Back to search' : '← Back to issues'}
            </button>
            <div className="p-4 rounded-xl bg-[var(--theme-bg-panel)]/50 border border-[var(--theme-border)]/50 space-y-3" data-testid="comicvine-confirm-card">
              <h4 className="text-sm font-bold text-[var(--theme-text-primary)]">Selected match</h4>
              <div className="flex items-start gap-3">
                {confirmIssue.image_url && (
                  <ImageWithLoading
                    src={confirmIssue.image_url}
                    alt=""
                    className="w-16 h-22 object-cover rounded-lg shrink-0"
                  />
                )}
                <div className="min-w-0">
                  <p className="text-sm font-bold text-[var(--theme-text-primary)]">{confirmSeriesName}</p>
                  <p className="text-sm text-[var(--theme-text-primary)]">
                    {confirmIssue.issue_number ? `#${confirmIssue.issue_number}` : ''}
                    {confirmIssue.name && ` — ${confirmIssue.name}`}
                  </p>
                  {confirmIssue.cover_date && (
                    <p className="text-xs text-[var(--theme-text-muted)] mt-1">{confirmIssue.cover_date}</p>
                  )}
                </div>
              </div>
              <p className="text-xs text-[var(--theme-text-muted)]">
                {directIssue
                  ? `You pasted the ComicVine URL for this issue. Confirming will map ${threadTitle} ${targetIssueLabel} to it.`
                  : `This will confirm ${threadTitle} ${targetIssueLabel} maps to this ComicVine issue.`}
              </p>
            </div>
            <button
              type="button"
              onClick={handleConfirm}
              disabled={isConfirming}
              className="w-full min-h-11 rounded-xl px-4 text-sm font-bold text-[var(--theme-primary-action-text)] bg-[var(--theme-primary-action)] hover:bg-[var(--theme-primary-action-hover)] transition disabled:opacity-50"
            >
              {isConfirming ? 'Confirming...' : 'Confirm Identity'}
            </button>
          </>
        )}

        {step === 'complete' && (
          <div className="space-y-4" data-testid="comicvine-mapping-complete">
            <p role="status" className="text-sm text-[var(--theme-text-primary)]">
              <span className="font-bold text-[var(--theme-text-primary)]">
                {threadTitle}
                {targetIssueLabel ? ` ${targetIssueLabel}` : ''}
              </span>{' '}
              is mapped to ComicVine.
            </p>
            <p className="text-sm text-[var(--theme-text-muted)]">
              This comic is done. You can close now, or review other issues from the same series separately.
            </p>
            <div className="space-y-2">
              <button
                type="button"
                onClick={handleDismissSiblings}
                data-testid="comicvine-map-only"
                className="w-full min-h-11 rounded-xl px-4 text-sm font-bold text-[var(--theme-primary-action-text)] bg-[var(--theme-primary-action)] hover:bg-[var(--theme-primary-action-hover)] transition"
              >
                Map this comic only
              </button>
              {siblingScope && (
                <button
                  type="button"
                  onClick={handleStartSiblingReview}
                  data-testid="comicvine-review-siblings"
                  className="w-full min-h-11 rounded-xl px-4 text-sm font-bold text-[var(--theme-text-primary)] bg-[var(--theme-bg-panel)]/60 border border-[var(--theme-border)]/50 hover:bg-[var(--theme-bg-hover)] transition"
                >
                  Review other series issues
                </button>
              )}
            </div>
          </div>
        )}

        {step === 'siblings' && issueId && siblingScope && (
          <SiblingSeriesMappingOffer
            originIssueId={issueId}
            provider={siblingScope.provider}
            providerSeriesExternalId={siblingScope.providerSeriesExternalId}
            seriesLabel={siblingScope.seriesLabel}
            onMapped={(confirmedIssueIds) => onSiblingsMapped?.(confirmedIssueIds)}
            onDismiss={handleDismissSiblings}
          />
        )}
      </div>
    </Modal>
  )
}
