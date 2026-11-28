import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { queryKeys } from '../../query/queryKeys'
import ImageWithLoading from '../../components/ImageWithLoading'
import { useRollBootstrap } from '../../hooks/useRollBootstrap'
import {
  useRollDieState,
  useRollEligibleIssueIds,
  useRollIssueCards,
} from '../../hooks/useRollResources'
import { useBugReportRestore } from '../../contexts/useBugReportRestore'
import {
  useResetDice,
  useDismissPending,
  useRoll,
  useUnsnooze,
  useSetDie,
} from '../../hooks/useRoll'
import { useSnooze } from '../../hooks/useSnooze'
import { useMoveToBack, useMoveToFront, useShuffleQueue, useActiveSeriesCount } from '../../hooks/useQueue'
import { useTasteDiscoveries } from '../../hooks/useTasteDiscoveries'
import { useComicIssueActions } from '../../hooks/useComicIssueActions'
import { useIssueCards } from '../../hooks/useIssueCards'
import { useRate } from '../../hooks'
import { getApiErrorDetail, getApiErrorStatus } from '../../utils/apiError'
import { isDiceSide } from '../../components/diceTypes'
import { threadsApi } from '../../services/api-threads'
import { readRollSnoozes } from '../../services/api-roll'
import type { Thread } from '../../types'
import type { RollBootstrapThread } from '../../types/rollBootstrap'
import type { ThreadMetadata } from './types'
import { useRollPageState } from './useRollPageState'
import { useRollBootstrapSync } from './useRollBootstrapSync'
import { useRollPendingSession } from './useRollPendingSession'
import { useRollRating } from './useRollRating'
import { useRollSnooze } from './useRollSnooze'
import { useRollActions } from './useRollActions'
import { useManualDirectRead } from './useManualDirectRead'
import { useRollModals } from './useRollModals'
import { useRollViewport } from './useRollViewport'
import { useRatingView } from './useRatingView'
import { RatingView } from './components/RatingView'
import { PostRateCopyPrompt } from './components/PostRateCopyPrompt'
import { LastReadStrip } from './components/LastReadStrip'
import { useRollLastRead } from '../../hooks/useRollLastRead'
import { useSnapshots, useUndo } from '../../hooks/useUndo'
import { useToast } from '../../contexts/useToast'
import { invalidateAfterRollDieModeUpdate, invalidateAfterUndo, invalidateDirectReadIssueSelection, invalidateRollBootstrapOnNavigation } from '../../query/cacheEffects'
import { resolveRollSelectedDie } from './selectedDie'
import { useCommittedRollWriteAt, useIsRollBootstrapCurrent, useRollCommittedPool } from './useRollCommittedPool'
import { isFunction, isWindowDefined } from '../../utils/runtimeChecks'
import { ThreadPool } from './components/ThreadPool'
import { resolveSnoozedSeriesCovers } from './resolveSnoozedSeriesCovers'
import { RollHeader } from './components/RollHeader'
import { RollFooter } from './components/RollFooter'
import { RollModals } from './components/RollModals'
import { TasteDiscoveryCard } from './components/TasteDiscoveryCard'
import { CoverFlight, type CoverFlightState } from './components/CoverFlight'
import { RollDiceButton } from './components/RollDiceButton'
import ReadingModeLauncher from '../../components/ReadingModeLauncher'
import { ReadingGraphProblemCard } from '../../components/ReadingGraphProblemCard'

/**
 * Decorative motion is skipped for reduced-motion readers; the outcome is not.
 * `matchMedia` is decoded with the runtimeChecks contract helper rather than a
 * bare `typeof` guard: a function at this DOM boundary is the browser's
 * `MediaQueryList` factory, so `.matches` is a boolean preference.
 */
function prefersReducedMotion(): boolean {
  return (
    isWindowDefined() &&
    isFunction(window.matchMedia) &&
    window.matchMedia('(prefers-reduced-motion: reduce)').matches
  )
}

/**
 * Route entry for the Roll page. The component composes the focused retained
 * feature modules (`useRollBootstrapSync`, `useRollPendingSession`,
 * `useRollRating`, `useRollSnooze`, `useRollActions`,
 * `useRollModals`, `useRollViewport`) plus the page-level navigation and
 * error boundary concerns.
 * Data and mutation ownership stays in the page so a second cache layer is
 * never introduced.
 */
export default function RollPage() {
  const state = useRollPageState()
  const navigate = useNavigate()
  const queryClient = useQueryClient()
  // Manual issue-tracking setup is not a random Roll offer migration.
  // Keep its completion in the direct issue card, not the Roll rating workspace.
  const directMigrationRef = useRef(false)

  const {
    data: bootstrap,
    refetch: refetchBootstrap,
    isPending: isBootstrapLoading,
    isError: isBootstrapError,
    error: bootstrapError,
    isRetrying: isBootstrapRetrying,
  } = useRollBootstrap()

  // Die-header surface migration (#4719): the scoped die resource is
  // authoritative for the selected die, ladder readout, die size and 3D
  // model. Bootstrap no longer carries die fields; the scoped query is the
  // only die source with a d6 default while it settles or fails.
  // Every committed die write seeds this cache with the die it committed, and
  // TanStack Query keeps that data when a later refetch fails. A failed refresh
  // therefore shows the last committed die, never a fabricated d6 (#6029).
  const { data: scopedDieState } = useRollDieState()
  // #4352: derive during render, no effect/no state. Scoped-only, defaulting
  // to d6 only before the reader's die has ever been read.
  const selectedDie = resolveRollSelectedDie(scopedDieState)

  // Eligible-pool surface migration (#4719): the scoped resource owns the
  // ordered thread ids for the current die, with the browser snooze cookie
  // passed exactly as Roll's offer sends it. Bootstrap remains the source of
  // each face's display metadata and the fallback while this query settles.
  const browserSnoozedThreadIds = readRollSnoozes()
  const eligibleRead = useRollEligibleIssueIds(browserSnoozedThreadIds)
  const scopedEligibleIssueIds = eligibleRead.data

  // Issue-card surface migration (#4719): enrich the visible eligible batch
  // from one bounded scoped read. Cards are authoritative for the fields they
  // carry; bootstrap remains the fallback while this query settles or fails.
  const cardsRead = useRollIssueCards(
    scopedEligibleIssueIds?.issue_ids ?? [],
  )
  const scopedIssueCards = cardsRead.data

  // The committed rate response seeds this cache, so the idle strip renders
  // the saved rating and updated stats without a second GET (#2720).
  const lastRead = useRollLastRead(bootstrap?.last_read ?? null)
  const lastReadKey = lastRead
    ? `${lastRead.lastRead.issue_id ?? 'none'}:${lastRead.lastRead.read_at ?? ''}`
    : null
  const [dismissedLastReadKey, setDismissedLastReadKey] = useState<string | null>(null)
  const showLastRead = lastRead != null && lastReadKey !== dismissedLastReadKey

  const handleBackToQueue = useCallback(() => {
    // Leaving for the queue is navigation, not resolution (issue #3761): the
    // pending read stays server-side, so the unresolved selection is still
    // there when the reader comes back. Mark the bootstrap cache stale so the
    // next active use (returning to Roll) refetches instead of replaying a
    // snapshot captured before the roll. This avoids an eager HTTP request on
    // navigation while preserving the no-stale-pending guarantee.
    void invalidateRollBootstrapOnNavigation(queryClient)
    navigate('/queue')
  }, [navigate, queryClient])

  const setDieMutation = useSetDie()
  const resetDiceMutation = useResetDice()
  const rollMutation = useRoll()
  const dismissPendingMutation = useDismissPending()
  const snoozeMutation = useSnooze()
  const moveToFrontMutation = useMoveToFront()
  const moveToBackMutation = useMoveToBack()
  const unsnoozeMutation = useUnsnooze()
  const shuffleQueueMutation = useShuffleQueue()
  const rateMutation = useRate()
  const { setRestoreAction, clearRestoreAction } = useBugReportRestore()
  const tasteDiscoveries = useTasteDiscoveries()
  const { showToast } = useToast()
  const undo = useUndo()

  // A committed snooze closes the rating view and the action sheet, so an
  // exhausted authoritative refresh can only be reported from the page. The
  // toast carries the refresh-only retry, which reloads Roll state without
  // repeating the snooze.
  const retrySnoozeRefresh = snoozeMutation.retryRefresh
  const reportSnoozeRefreshFailed = useCallback((refreshError: unknown) => {
    showToast(
      `Snoozed, but the Roll pool did not refresh. ${getApiErrorDetail(refreshError)}`,
      'error',
      {
        label: 'Retry refresh',
        onClick: () => {
          void retrySnoozeRefresh()
        },
      },
    )
  }, [showToast, retrySnoozeRefresh])

  useRollBootstrapSync({
    isBootstrapError,
    bootstrapError,
    navigate,
  })

  const [resetDiceError, setResetDiceError] = useState('')

  const handleResetDice = useCallback(async () => {
    setResetDiceError('')
    try {
      await resetDiceMutation.mutate()
      state.setIsRolling(false)
      state.setIsRatingView(false)
      state.setRolledResult(null)
      state.setSelectedThreadId(null)
      state.setActiveRatingThread(null)
      state.setErrorMessage('')
      return true
    } catch (error: unknown) {
      setResetDiceError(getApiErrorDetail(error))
      return false
    }
  }, [resetDiceMutation, state])

  const rollPool = useMemo(() => bootstrap?.roll_pool ?? [], [bootstrap?.roll_pool])

  // A bootstrap fetched before the latest committed write (a failed refetch
  // keeps it cached) still names the pre-write pending offer. It must never
  // re-open that offer over the committed winner, so only a current bootstrap
  // hydrates the pending roll (#6029).
  const committedWriteAt = useCommittedRollWriteAt()
  const bootstrapIsCurrent = useIsRollBootstrapCurrent(committedWriteAt)
  // Pending-roll consumers (hydration, the die tap that re-opens a pending
  // roll, the pending-only snooze guard) read this view: a pre-write
  // bootstrap keeps its other fields but names no pending offer.
  const pendingBootstrap = useMemo(
    () =>
      bootstrapIsCurrent || !bootstrap
        ? bootstrap
        : { ...bootstrap, pending_thread_id: null, active_thread: null, last_rolled_result: null },
    [bootstrap, bootstrapIsCurrent],
  )
  useRollPendingSession({ state, bootstrap: pendingBootstrap, rollPool })

  // A committed cancel whose follow-up refresh failed: the rating view has
  // closed, so the page reports it with a refresh-only retry.
  const reportCancelRefreshFailed = useCallback((refreshError: unknown) => {
    showToast(
      `Roll cancelled, but the page did not refresh. ${getApiErrorDetail(refreshError)}`,
      'error',
      {
        label: 'Retry refresh',
        onClick: () => {
          void invalidateAfterRollDieModeUpdate(queryClient)
        },
      },
    )
  }, [showToast, queryClient])

  // The manual rating session writes through the exact issue's direct command,
  // never through the roll offer mutation. The hook owns one retry key per
  // intent; the rating hook adds the in-flight guard for repeated clicks.
  const manualIssueId = state.manualDirectRead?.issueId ?? null
  const directReadActions = useComicIssueActions(manualIssueId ?? 0)
  const saveManualDirectRead = useCallback(
    async (ratingValue: number) => {
      if (manualIssueId == null) throw new Error('Unable to determine issue ID for rating')
      if (directReadActions.isPending) return
      await directReadActions.markReadAndRate(ratingValue)
    },
    [directReadActions, manualIssueId],
  )

  const rating = useRollRating({
    state,
    bootstrap,
    rateMutation,
    dismissPendingMutation,
    refetchBootstrap,
    saveManualDirectRead,
    onRefreshFailed: reportCancelRefreshFailed,
  })

  // Manual Read Now: resolve the exact owned issue (never a different frontier
  // comic), then enter the same page-level rating workspace a roll uses.
  const openTrackingSetupForManualRead = useCallback(
    (thread: RollBootstrapThread) => {
      directMigrationRef.current = true
      state.setSelectedThread(thread)
      state.setThreadToMigrate({
        id: thread.id,
        title: thread.title,
        format: thread.format,
        issues_remaining: 0,
        queue_position: 0,
        total_issues: null,
        reading_progress: null,
        issue_id: thread.issue_id ?? null,
        issue_number: thread.issue_number ?? null,
        next_issue_id: null,
        next_issue_number: null,
        last_rolled_result: null,
      })
      state.setShowMigrationDialog(true)
    },
    [state],
  )
  const manualRead = useManualDirectRead({
    state,
    bootstrap,
    enterRatingView: rating.enterRatingView,
    onTrackingRequired: openTrackingSetupForManualRead,
  })
  const startManualRead = useCallback(
    (thread: RollBootstrapThread) => {
      void manualRead.openManualDirectRead(thread)
    },
    [manualRead],
  )

  // Undoing a rating restores the snapshot the rating itself wrote, which is the
  // newest one while nothing else has been rated since (#3194). The list stays
  // disabled until a just-rated notice is on screen so Roll costs nothing at
  // rest, and the click path re-reads it before acting so a second rating inside
  // the snapshot query's stale window cannot undo two ratings at once.
  const undoSessionId = rating.lastRated ? bootstrap?.session_id ?? null : null
  const { data: undoSnapshots, refetch: refetchUndoSnapshots } = useSnapshots(undoSessionId)
  const latestUndoSnapshot = undoSnapshots?.snapshots[0]
  const canUndoLastRating =
    latestUndoSnapshot != null && latestUndoSnapshot.description !== 'Session start'

  const { mainDieRef, ratingViewTopRef } = useRollViewport({
    isRatingView: state.isRatingView,
  })

  // Presentation-only transition state. The roll mutation and its authoritative
  // winner are untouched by this capture; a missing cover or reduced motion
  // simply skips the decorative expansion.
  const [coverFlight, setCoverFlight] = useState<CoverFlightState | null>(null)

  const captureCoverFlight = useCallback((threadId: number): CoverFlightState | null => {
    if (prefersReducedMotion()) return null
    const cover = document.querySelector<HTMLElement>(
      `[data-roll-face][data-roll-thread-id="${threadId}"]`,
    )
    const rect = cover?.getBoundingClientRect()
    const image = cover?.querySelector<HTMLImageElement>('.roll-cover-art')
    const url = image?.currentSrc || image?.getAttribute('src')
    if (!rect || rect.width === 0 || !url) return null
    return {
      url,
      rect: { left: rect.left, top: rect.top, width: rect.width, height: rect.height },
    }
  }, [])

  useEffect(() => {
    if (!state.isRatingView) setCoverFlight(null)
  }, [state.isRatingView])

  const finishCoverFlight = useCallback(() => setCoverFlight(null), [])

  const enterRatingViewFromRoll = useCallback(
    async (
      threadId: number | null,
      result?: number | null,
      metadata?: ThreadMetadata | null,
    ) => {
      setCoverFlight(threadId != null ? captureCoverFlight(threadId) : null)
      await rating.enterRatingView(threadId, result, metadata)
    },
    [captureCoverFlight, rating],
  )

  // Entering the rating view unmounts the die that held keyboard focus,
  // which drops focus to document.body and forces a keyboard user to re-tab
  // through the whole shell to reach the result. The rating region owns the
  // restore, so every entry path (roll, skip, read, stale read, recovery, and
  // pending-session hydration) is covered by one effect instead of a
  // per-caller timer (#3147).
  useEffect(() => {
    if (!state.isRatingView) return
    ratingViewTopRef.current?.focus()
  }, [state.isRatingView, ratingViewTopRef])

  const snooze = useRollSnooze({
    state,
    snoozeMutation,
    rerollMutation: rollMutation,
    unsnoozeMutation,
    enterRatingView: rating.enterRatingView,
    refetchBootstrap,
    onRefreshFailed: reportSnoozeRefreshFailed,
  })

  const actions = useRollActions({
    state,
    bootstrap: pendingBootstrap,
    rollPool,
    navigate,
    mutations: {
      setDieMutation,
      rollMutation,
      snoozeMutation,
      moveToFrontMutation,
      moveToBackMutation,
      unsnoozeMutation,
      shuffleQueueMutation,
    },
    refetchBootstrap,
    enterRatingView: enterRatingViewFromRoll,
    onManualRead: startManualRead,
    onSnoozeRefreshFailed: reportSnoozeRefreshFailed,
  })

  const modals = useRollModals({
    state,
    bootstrap,
    setRestoreAction,
    clearRestoreAction,
    onManualRead: startManualRead,
  })

  // The shuffle confirmation has to name the whole-queue blast radius, and the
  // Roll bootstrap only carries the die-sized roll_pool, so the authoritative
  // active-series total is fetched while the confirmation is actually open.
  const activeSeriesCount = useActiveSeriesCount(state.isShuffleOpen)

  const handleSetCurrentIssue = async (issueNumber: string) => {
    if (!state.selectedThread) return
    try {
      const response = await threadsApi.setCurrentIssue(state.selectedThread.id, issueNumber)
      await refetchBootstrap()
      const threadMetadata: ThreadMetadata = {
        id: response.thread_id,
        title: response.title,
        format: response.format,
        issues_remaining: response.issues_remaining,
        queue_position: response.queue_position,
        total_issues: response.total_issues,
        reading_progress: response.reading_progress ?? null,
        issue_id: response.issue_id,
        issue_number: response.issue_number,
        next_issue_id: response.next_issue_id,
        next_issue_number: response.next_issue_number,
        last_rolled_result: null,
      }
      state.suppressPendingAutoOpenRef.current = true
      rating.enterRatingView(response.thread_id, null, threadMetadata)
    } catch (error) {
      console.error('Set current issue failed:', error)
      throw error
    }
  }

  const handleUndoRating = async () => {
    const rated = rating.lastRated
    const sessionId = bootstrap?.session_id
    if (!rated || sessionId == null) return

    try {
      const freshSnapshots = await refetchUndoSnapshots()
      const snapshot = freshSnapshots.data?.snapshots[0]
      if (!snapshot || snapshot.description === 'Session start') {
        showToast('No undo point is recorded for this rating.', 'error')
        return
      }

      await undo.mutate({ sessionId, snapshotId: snapshot.id })
      showToast(`Rating for "${rated.title} ${rated.issueNumber}" has been undone`, 'success')
      // Drop the notice before the refresh lands: the restored state is the
      // one the reader asked for, and keeping a "you just rated" prompt up
      // over a state where the rating no longer exists is the stale read #3194.
      rating.clearLastRated()
      await invalidateAfterUndo(queryClient)
    } catch (error) {
      console.error('Undo failed:', error)
      showToast('Failed to undo rating. Please try again.', 'error')
    }
  }

  const ratingViewData = useRatingView({
    state,
    currentDie: selectedDie,
    readerContextRequested: rating.readerContextRequested,
    readingContextRequested: rating.readingContextRequested,
    readingBoundariesRequested: rating.readingBoundariesRequested,
    readingOrders: rating.readingOrders,
    connectedThreads: rating.connectedThreads,
    onShowContext: () => rating.fetchReadingContext(state.activeRatingThread?.id ?? null),
    onShowBoundaries: () => rating.fetchReadingBoundaries(),
    readingOrdersIsLoading: rating.readingOrdersIsLoading,
    readingOrdersError: rating.readingOrdersError,
    connectedThreadsIsLoading: rating.connectedThreadsIsLoading,
    connectedThreadsError: rating.connectedThreadsError,
    rating,
    snooze,
    rateMutation,
    snoozeMutation,
    rerollMutation: rollMutation,
    // A manual read has no offer to reroll: that command would fabricate a
    // roll and disturb an unrelated pending offer (#6030).
    onReroll: state.manualDirectRead ? undefined : snooze.handleReroll,
    onResetDice: () => state.setIsDieModalOpen(true),
    dismissPendingMutation,
    ratingViewTopRef,
  })

  const snoozedThreads = bootstrap?.snoozed_threads ?? []
  // Snoozed bootstrap summaries have no owned issue id. Reuse cached
  // series projections, then at most one bounded Queue page; never scan an
  // arbitrary number of pages just to paint a shelf thumbnail.
  const snoozedCoverQuery = useQuery({
    queryKey: queryKeys.roll.snoozedSeriesCovers(snoozedThreads.map((thread) => thread.id)),
    queryFn: () => resolveSnoozedSeriesCovers(snoozedThreads, queryClient),
    enabled: state.snoozedExpanded && snoozedThreads.length > 0 && !state.isRatingView,
    // Reopening after mapping corrections must never retain a stale cover.
    staleTime: 0,
  })
  // Derived die drives the pool cutoff and 3D model; scoped-only with a d6
  // default (see `resolveRollSelectedDie` above).
  const effectiveDie = selectedDie
  const dieSize = effectiveDie || 6
  // One projection for the board, gallery, header count and offset badge: the
  // committed pool from a read fetched after the latest committed die write,
  // or an explicit updating/unavailable state - never a mix of a fresh and a
  // stale read (#6029).
  const committedPool = useRollCommittedPool({
    bootstrapPool: rollPool,
    bootstrapIsError: isBootstrapError,
    bootstrapIsCurrent,
    committedWriteAt,
    committedDie: dieSize,
    eligible: eligibleRead,
    cards: scopedIssueCards?.items ?? [],
    cardsPending: cardsRead.isFetching ?? false,
  })
  const pool = committedPool.pool.filter(
    (thread) =>
      !state.isRatingView || thread.id !== (state.selectedThreadId ? Number(state.selectedThreadId) : null),
  )
  // Refresh-only recovery: refetch the Roll reads, never repeat a write.
  const retryPoolRefresh = useCallback(() => {
    void invalidateAfterRollDieModeUpdate(queryClient)
  }, [queryClient])
  const displayDie = isDiceSide(effectiveDie) ? effectiveDie : 6
  // Rate artwork comes from the same bounded card projection as the board, so
  // the scrim never triggers another per-cover metadata request (#5981).
  const ratingIssueId =
    state.activeRatingThread?.issue_id ?? state.activeRatingThread?.next_issue_id ?? null
  // Out-of-pool and blocked manual reads have no card in the die projection.
  // One bounded card lookup hydrates the same backdrop without eligibility gating.
  const manualCardRead = useIssueCards(
    state.manualDirectRead?.issueId != null ? [state.manualDirectRead.issueId] : [],
    { enabled: state.manualDirectRead?.issueId != null },
  )
  const ratingArtUrl = useMemo(
    () =>
      ratingIssueId == null
        ? null
        : scopedIssueCards?.items.find((card) => card.issue_id === ratingIssueId)
            ?.cover_image_url ??
          manualCardRead.data?.find((card) => card.issue_id === ratingIssueId)
            ?.cover_image_url ??
          null,
    [ratingIssueId, scopedIssueCards, manualCardRead.data],
  )
  // Rolled state is derived from the pending roll itself, not tracked
  // separately. Clearing the pending roll (rate/snooze/cancel/reset-dice)
  // nulls `rolledResult`, so the die falls back to its idle state.
  const hasRolled = state.rolledResult != null
 
  if (isBootstrapLoading && !bootstrap && !isBootstrapError) {
    // A timed-out bootstrap stays pending through the shared retry policy
    // (issue #3429). Once an attempt has failed, say so and offer recovery
    // instead of holding a bare spinner until retries exhaust. isBootstrapRetrying
    // stays true across a user-initiated retry, so pressing Retry never drops
    // the user back onto the bare splash.
    if (isBootstrapRetrying) {
      return (
        <div className="min-h-screen flex flex-col items-center justify-center p-4">
          <div className="text-center space-y-4">
            <p
              role="status"
              className="text-center text-[var(--theme-text-muted)] font-black uppercase tracking-widest text-[10px]"
            >
              Still loading… your library is safe.
            </p>
            <button
              type="button"
              onClick={() => refetchBootstrap()}
              className="px-4 py-2 bg-[var(--theme-warning)]/20 border border-[var(--theme-warning)]/50 rounded-lg text-xs font-black uppercase tracking-widest text-[var(--theme-warning)] hover:bg-[var(--theme-warning)]/30 transition-colors"
            >
              Retry
            </button>
          </div>
        </div>
      )
    }
    return (
      <div className="text-center py-10 text-[var(--theme-text-dim)] font-black uppercase tracking-widest text-[10px]">
        Loading...
      </div>
    )
  }

  // Session Error is for a page with no Roll state at all, or an expired
  // session. A failed refetch over cached state stays on the page: the
  // committed pool projection withholds whatever it cannot vouch for (#6029).
  if (!bootstrap || (isBootstrapError && getApiErrorStatus(bootstrapError) === 401)) {
    const errorDetail = getApiErrorDetail(bootstrapError)
    const status = getApiErrorStatus(bootstrapError)
    return (
      <div className="min-h-screen flex flex-col items-center justify-center p-4">
        <div className="text-center space-y-4">
          <div className="text-4xl">⚠️</div>
          <h2 className="text-xl font-black text-[var(--theme-text-primary)] uppercase tracking-wider">Session Error</h2>
          <p className="text-sm text-[var(--theme-text-muted)]">{errorDetail}</p>
          {status === 401 ? (
            <button
              onClick={() => navigate('/login')}
              className="px-4 py-2 bg-[var(--theme-warning)]/20 border border-[var(--theme-warning)]/50 rounded-lg text-xs font-black uppercase tracking-widest text-[var(--theme-warning)] hover:bg-[var(--theme-warning)]/30 transition-colors"
            >
              Go to Login
            </button>
          ) : (
            <button
              onClick={() => refetchBootstrap()}
              className="px-4 py-2 bg-[var(--theme-comic-accent)]/20 border border-[var(--theme-comic-accent)]/50 rounded-lg text-xs font-black uppercase tracking-widest text-[var(--theme-comic-accent)] hover:bg-[var(--theme-comic-accent)]/30 transition-colors"
            >
              Retry
            </button>
          )}
        </div>
      </div>
    )
  }

  return (
    <div className="min-h-screen flex flex-col">
      <RollHeader
        bootstrap={bootstrap}
        currentDie={selectedDie}
        dieSize={dieSize}
        displayDie={displayDie}
        snoozedThreads={snoozedThreads}
        pool={pool}
        isRatingView={state.isRatingView}
        setDiePending={setDieMutation.isPending}
        onSetDie={actions.handleSetDie}
        onOpenOverride={modals.openOverrideModal}
        onOpenDieModal={() => state.setIsDieModalOpen(true)}
        onBackToQueue={handleBackToQueue}
        dieState={scopedDieState ?? null}
      />

      <ReadingModeLauncher />

      <div className="px-4 md:px-6 pt-4">
        <ReadingGraphProblemCard />
      </div>

      <div className="flex-1 flex flex-col min-h-0">
        {manualRead.isResolving && !state.isRatingView && (
          <p
            role="status"
            data-testid="manual-read-loading"
            className="mx-4 mt-3 text-sm text-[var(--theme-text-muted)]"
          >
            Loading exact issue…
          </p>
        )}
        {/* Explicit resolution failure for manual Read Now. The reader keeps
            Roll state and gets a retry instead of a silently substituted comic. */}
        {manualRead.error && !state.isRatingView && (
          <div
            role="alert"
            data-testid="manual-read-error"
            className="mx-4 mt-3 surface-panel rounded-xl p-3 text-sm"
          >
            <p className="text-[var(--theme-error)]">{manualRead.error}</p>
            <div className="mt-2 flex flex-wrap gap-2">
              <button
                type="button"
                onClick={manualRead.retryManualDirectRead}
                className="min-h-9 rounded-lg px-3 font-bold text-[var(--theme-primary-action)] hover:underline"
              >
                Retry
              </button>
              {state.selectedThread && (
                <button
                  type="button"
                  onClick={() => openTrackingSetupForManualRead(state.selectedThread!)}
                  className="min-h-9 rounded-lg px-3 font-bold text-[var(--theme-primary-action)] hover:underline"
                >
                  Set up issue tracking
                </button>
              )}
              <button
                type="button"
                onClick={manualRead.clearError}
                className="min-h-9 rounded-lg px-3 font-bold text-[var(--theme-text-muted)] hover:underline"
              >
                Dismiss
              </button>
            </div>
          </div>
        )}

        {/* Rating mode is a page-level composition, not one giant generic
            rounded panel: the ambient glow stays as page atmosphere while the
            workspace keeps its own region framing (issue #2712). */}
        <div
          data-testid="roll-workspace"
          className={`flex-1 flex flex-col relative ${state.isRatingView ? '' : 'md:surface-panel md:rounded-xl'}`}
        >
          <div className="absolute top-1/2 left-1/2 -translate-x-1/2 -translate-y-1/2 w-72 h-72 md:w-80 md:h-80 bg-[var(--theme-comic-accent)]/15 rounded-full blur-[100px] md:blur-[120px] pointer-events-none"></div>
          {state.isRatingView && ratingArtUrl ? (
            <div className="roll-rate-backdrop" aria-hidden="true">
              <div className="roll-rate-art">
                <ImageWithLoading
                  src={ratingArtUrl}
                  alt=""
                  loading="eager"
                  className="roll-rate-art-image"
                />
              </div>
              <div className="roll-rate-scrim" />
            </div>
          ) : null}
          {state.isRatingView && coverFlight ? (
            <CoverFlight flight={coverFlight} onDone={finishCoverFlight} />
          ) : null}
          <div className="flex-1 flex flex-col">
            {state.isRatingView ? (
              <div
                className={`roll-rate-stage ${coverFlight ? 'roll-rate-stage-entering' : ''}`}
                data-testid={state.manualDirectRead ? 'manual-rating-stage' : 'rolled-rating-stage'}
              >
                <RatingView data={ratingViewData} />
              </div>
            ) : null}

            {!state.isRatingView &&
              (lastRead ? (
                showLastRead ? (
                  <LastReadStrip
                    view={lastRead}
                    onDismiss={() => setDismissedLastReadKey(lastReadKey)}
                    onRollAgain={actions.handleRoll}
                    onUndo={handleUndoRating}
                    undoPending={undo.isPending}
                    canUndo={canUndoLastRating}
                  />
                ) : null
              ) : (
                <PostRateCopyPrompt
                  reference={rating.lastRated}
                  onDismiss={rating.clearLastRated}
                  onUndo={handleUndoRating}
                  undoPending={undo.isPending}
                  canUndo={canUndoLastRating}
                />
              ))}

            {!state.isRatingView && (
              <TasteDiscoveryCard
                discovery={tasteDiscoveries.current}
                onRespond={tasteDiscoveries.respond}
                onDismiss={tasteDiscoveries.dismiss}
              />
            )}

            <ThreadPool
              pool={pool}
              dieSize={dieSize}
              isRatingView={state.isRatingView}
              selectedThreadId={state.selectedThreadId}
              // Empty-pool explanation migration (#4719): the scoped eligible
              // resource carries the server-computed reason from the same
              // Option E inputs as bootstrap, so it is authoritative once
              // settled. Bootstrap remains the fallback while the scoped
              // query is pending or failed. The copy and CTA stay exactly the
              // same four-way variants `ThreadPool` already renders.
              emptyPoolReason={scopedEligibleIssueIds?.pool_reason ?? bootstrap?.pool_reason}

              snoozedThreads={snoozedThreads}
              snoozedCount={bootstrap?.snoozed_count ?? snoozedThreads.length}
              snoozedCovers={snoozedCoverQuery.data}
              poolStatus={committedPool.status}
              onRetryPool={retryPoolRefresh}
              browserSnoozedThreadIds={browserSnoozedThreadIds}
              issueCards={scopedIssueCards ?? null}
              snoozedExpanded={state.snoozedExpanded}
              onThreadClick={actions.handleThreadClick}
              onUnsnooze={snooze.handleUnsnooze}
              onToggleSnoozed={() => state.setSnoozedExpanded(!state.snoozedExpanded)}

              onShuffle={actions.handleShufflePool}
              unsnoozeIsPending={false}
              shuffleIsPending={shuffleQueueMutation.isPending}
              onResetDice={handleResetDice}
              resetDicePending={resetDiceMutation.isPending}
              resetDiceError={resetDiceError}
              presentation={{
                isRolling: state.isRolling,
                dieSlot: (
                  <RollDiceButton
                    sides={displayDie}
                    value={Math.max(1, Math.min(state.rolledResult ?? 1, displayDie))}
                    isRolling={state.isRolling}
                    hasRolled={hasRolled}
                    dieRef={mainDieRef}
                    onRoll={actions.handleRoll}
                  />
                ),
              }}
            />
          </div>
        </div>

        <div id="explosion-layer" className="explosion-wrap"></div>

        {state.isRatingView && <RollFooter />}

        <RollModals
          showMigrationDialog={state.showMigrationDialog}
          threadToMigrate={state.threadToMigrate}
          onMigrationComplete={(thread: Thread) => {
            if (!directMigrationRef.current) {
              rating.handleMigrationComplete(thread)
              return
            }
            directMigrationRef.current = false
            state.setShowMigrationDialog(false)
            state.setThreadToMigrate(null)
            void invalidateDirectReadIssueSelection(queryClient, thread.id)
            const source = state.selectedThread
            if (source) {
              const exactIssueId = thread.next_unread_issue_id ?? null
              void manualRead.openManualDirectRead(
                {
                  ...source,
                  issue_id: exactIssueId,
                  issue_number: thread.next_unread_issue_number ?? null,
                },
                exactIssueId,
              )
            }
          }}
          onMigrationSkip={() => {
            if (!directMigrationRef.current) {
              rating.handleMigrationSkip()
              return
            }
            directMigrationRef.current = false
            state.setShowMigrationDialog(false)
            state.setThreadToMigrate(null)
            manualRead.reportManualReadError(
              'This series has no individually tracked unread issue. Set up issue tracking to read it directly.',
            )
          }}
          onMigrationClose={() => {
            if (!directMigrationRef.current) {
              rating.handleMigrationClose()
              return
            }
            directMigrationRef.current = false
            state.setShowMigrationDialog(false)
            state.setThreadToMigrate(null)
            manualRead.reportManualReadError(
              'Issue tracking is required to read this series directly. Nothing was saved.',
            )
          }}
          showSimpleMigration={state.showSimpleMigration}
          activeRatingThread={state.activeRatingThread}
          onSimpleMigrationComplete={rating.handleSimpleMigrationComplete}
          onCloseSimpleMigration={() => state.setShowSimpleMigration(false)}
          isOverrideOpen={state.isOverrideOpen}
          overrideThreads={modals.overrideThreads}
          overrideThreadId={state.overrideThreadId}
          onOverrideThreadIdChange={state.setOverrideThreadId}
          overrideErrorMessage={state.overrideErrorMessage}
          onSubmitOverride={modals.handleOverrideSubmit}
          snoozedThreads={snoozedThreads}
          onCloseOverride={modals.closeOverrideModal}
          isDieModalOpen={state.isDieModalOpen}
          onCloseDieModal={() => state.setIsDieModalOpen(false)}
          currentDie={effectiveDie}
          onSetDie={actions.handleSetDie}
          onResetDice={handleResetDice}
          resetDicePending={resetDiceMutation.isPending}
          resetDiceError={resetDiceError}
          setDiePending={setDieMutation.isPending}
          isActionSheetOpen={state.isActionSheetOpen}
          selectedThread={state.selectedThread}
          pendingThreadId={bootstrap.pending_thread_id}
          onCloseActionSheet={() => state.setIsActionSheetOpen(false)}
          onAction={actions.handleAction}
          isSetCurrentIssueOpen={state.isSetCurrentIssueOpen}
          onCloseSetCurrentIssue={() => state.setIsSetCurrentIssueOpen(false)}
          onSetCurrentIssue={handleSetCurrentIssue}
          isShuffleOpen={state.isShuffleOpen}
          onShuffleConfirm={actions.performShuffle}
          onShuffleCancel={() => {
            state.setShuffleError('')
            state.setIsShuffleOpen(false)
          }}
          shufflePending={shuffleQueueMutation.isPending}
          shuffleError={state.shuffleError}
          seriesCount={activeSeriesCount ?? 0}
        />
      </div>
    </div>
  )
}