import { useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react'
import { DICE_LADDER } from '../../components/diceLadder'
import { useNavigate } from 'react-router-dom'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { queryKeys } from '../../query/queryKeys'
import { useIssueCover } from '../../hooks/useIssueCover'
import { coverUrlForDisplay } from '../../utils/coverImageSource'
import {
  useRollDieState,
  useRollEligibleIssueIds,
  useRollIssueCards,
} from '../../hooks/useRollResources'
import { useBugReportRestore } from '../../contexts/useBugReportRestore'
import {
  useResetDice,
  useRoll,
  useReroll,
  useUnsnooze,
  useSetDie,
} from '../../hooks/useRoll'
import { AuthContext } from '../../contexts/AuthContext'
import { useRollPendingSelectionController } from '../../state/rollPendingSelection'
import { useSnooze } from '../../hooks/useSnooze'
import { useMoveToBack, useMoveToFront, useShuffleQueue, useActiveSeriesCount } from '../../hooks/useQueue'
import { useRate } from '../../hooks'
import { getApiErrorDetail, getApiErrorStatus } from '../../utils/apiError'
import DataSourceCredit, { comicVineSource } from '../../components/DataSourceCredit'
import { isDiceSide } from '../../components/diceTypes'
import type { DiceFaceArt } from '../../components/diceTypes'
import { readRollSnoozes } from '../../services/api-roll'
import type { Thread } from '../../types'
import type { ThreadMetadata } from './types'
import { useRollPageState } from './useRollPageState'
import { useRollPendingSession } from './useRollPendingSession'
import { useRollRating } from './useRollRating'
import { useRollSnooze } from './useRollSnooze'
import { useRollActions } from './useRollActions'
import { useRollModals } from './useRollModals'
import { useRollViewport } from './useRollViewport'
import { useDirectReadReturnFocus } from './useDirectReadReturnFocus'
import { useRollDieMedia } from './useRollDieMedia'
import { useRatingView } from './useRatingView'
import { RatingView } from './components/RatingView'
import { ManualRatingView } from './components/ManualRatingView'
import { DirectReadIssuePanel } from '../../components/DirectReadIssuePanel'
import { PostRateCopyPrompt } from './components/PostRateCopyPrompt'
import { LastReadStrip } from './components/LastReadStrip'
import FloatingPanel from '../../components/FloatingPanel'
import { useRollLastRead } from '../../hooks/useRollLastRead'
import { useToast } from '../../contexts/useToast'
import { invalidateDirectReadIssueSelection } from '../../query/cacheEffects'
import { refetchRollScopedResources } from '../../query/rollCacheEffects'
import { resolveRollSelectedDie } from './selectedDie'
import {
  useCommittedRollWriteAt,
  useRollCommittedPool,
  useRollSilentRefreshAt,
} from './useRollCommittedPool'
import { countActionFaces, diceFaceArtFromPlan } from './rollFacePlan'
import { ThreadPool } from './components/ThreadPool'
import { BlockedPoolRecovery } from './components/BlockedPoolRecovery'
import { RollTagFiltersBar, RollTagFiltersClearButton } from './components/RollTagFiltersBar'
import { useBlockedPoolRecovery } from './useBlockedPoolRecovery'
import { resolveSnoozedSeriesCovers } from './resolveSnoozedSeriesCovers'
import { RollHeader, ROLL_BACK_ACTION_CLASSES } from './components/RollHeader'
import { RollModals } from './components/RollModals'
import { RollLoading, RollSessionError } from './components/RollPageFallbacks'
import { CoverFlight } from './components/CoverFlight'
import { RateCoverBackdrop } from './components/RateCoverBackdrop'
import { readRateRect, resolveSettleSignal, withExitTransition } from './rateTransition'
import type { RatingExitIntent } from './rateTransition'
import { useRateTransition } from './useRateTransition'
import { useRollPageHandlers } from './useRollPageHandlers'
import { RollDiceButton } from './components/RollDiceButton'
import { SelectionAnimationPlaceholder } from './selectionAnimations/SelectionAnimationPlaceholder'
import { RollErrorNotice } from './components/RollErrorNotice'
import { RollGraphProblemCard } from './components/RollGraphProblemCard'
import ReadingModeLauncher from '../../components/ReadingModeLauncher'
/**
 * Route entry for the Roll page. The component composes the focused retained
 * feature modules (`useRollPendingSession`,
 * `useRollRating`, `useRollSnooze`, `useRollActions`,
 * `useRollModals`, `useRollViewport`) plus the page-level navigation and
 * error boundary concerns.
 * Data and mutation ownership stays in the page so a second cache layer is
 * never introduced.
 */
export default function RollPage() {
  const state = useRollPageState()
  const manualReadOpen = state.isDirectReadOpen && state.selectedThread != null
  const rateWorkspaceOpen = state.isRatingView || manualReadOpen
  const navigate = useNavigate()
  const queryClient = useQueryClient()
  // Manual issue-tracking setup is not a random Roll offer migration.
  // Keep its completion in the direct issue card, not the Roll rating workspace.
  const directMigrationRef = useRef(false)
  const closeDirectMigration = (after?: () => void) => {
    if (!directMigrationRef.current) return false
    directMigrationRef.current = false
    state.setShowMigrationDialog(false); state.setThreadToMigrate(null)
    after?.(); state.setIsDirectReadOpen(true)
    return true
  }
  // The candidates trigger is the stable Roll control a direct read is reached
  // from; the actual opener lives in an action-sheet Modal that unmounts.
  const candidatesTriggerRef = useDirectReadReturnFocus(manualReadOpen)
  // Why the Rate workspace last closed; consumed by `useRollViewport` on the
  // actual close so a failed save that keeps Rate open cannot spend it.
  const ratingExitIntentRef = useRef<RatingExitIntent>('dismissed')
  const {
    data: scopedDieState,
    isPending: isDieStateLoading,
    isError: isDieStateError,
    error: dieStateError,
  } = useRollDieState()
  // #4352: derive during render, no effect/no state. Scoped-only, defaulting
  // to d6 only before the reader's die has ever been read.
  const selectedDie = resolveRollSelectedDie(scopedDieState)
  // Browser-owned pending selection (#6493), partitioned by the signed-in
  // user's id. The store falls back to a pre-auth partition only until an id
  // is known, so a logout/account switch never surfaces another reader's
  // selection.
  const auth = useContext(AuthContext)
  const pendingUserId = auth?.user?.id ?? null
  const pendingSelection = useRollPendingSelectionController(pendingUserId)

  // One refresh entry point for every Roll surface: the scoped resources are
  // the only pool authority, so a caller never fetches a monolithic snapshot.
  const refetchRollPool = useCallback(async () => {
    await refetchRollScopedResources(queryClient)
  }, [queryClient])

  // Eligible-pool surface migration (#4719): the scoped resource owns the
  // ordered thread ids for the current die, with the browser snooze cookie
  // passed exactly as Roll's offer sends it.
  const browserSnoozedThreadIds = readRollSnoozes()
  // The hook reads the same browser snooze cookie at request time, so every
  // consumer shares one canonical pool query (#7492).
  const eligibleRead = useRollEligibleIssueIds()
  const scopedEligibleIssueIds = eligibleRead.data
  // All-blocked empty state (#6156): name the first readable comic and its
  // blocker from one bounded Queue page and boundary batch, only while blocked.
  const poolReason = scopedEligibleIssueIds?.pool_reason
  const blockedPoolRecovery = useBlockedPoolRecovery(poolReason === 'all_blocked')

  // Issue-card surface migration (#4719): enrich the visible eligible batch
  // from one bounded scoped read. Cards are authoritative for the fields they
  // carry, and the pool projection below withholds a window they cannot map.
  const cardsRead = useRollIssueCards(
    scopedEligibleIssueIds?.issue_ids ?? [],
  )
  const scopedIssueCards = cardsRead.data
  // One bounded card projection already loaded for the die board is the first
  // source of rating artwork. A restored offer that outlived the eligible batch
  // reads the same cover from the shared per-issue cache instead of issuing a
  // second card request just to recover it (#6111). The exact URL is retained
  // in the post-rate notice, so no later surface asks Comic Vine again.
  const ratingIssueId =
    state.activeRatingThread?.issue_id ?? state.activeRatingThread?.next_issue_id ?? null
  const poolRatingCard = scopedIssueCards?.items.find((card) => card.issue_id === ratingIssueId)
  const cachedRatingCover = useIssueCover(ratingIssueId)
  const ratingArtUrl = poolRatingCard?.cover_image_url ?? cachedRatingCover
  // The Rate background upgrades to the provider's original only after it has
  // decoded; the already-loaded medium cover stays visible until then (#6638).
  const ratingFullArtUrl = coverUrlForDisplay(ratingArtUrl, 'full')
  // The committed pool is the single projection the board, gallery, header
  // count and pending-session hydration read (#6029). It never mixes a read
  // fetched before the latest committed write with a newer one.
  const cardItems = useMemo(() => scopedIssueCards?.items ?? [], [scopedIssueCards?.items])
  const dieSize = selectedDie || 6
  const committedWriteAt = useCommittedRollWriteAt()
  const committedPool = useRollCommittedPool({
    committedWriteAt,
    silentRefreshAt: useRollSilentRefreshAt(),
    committedDie: dieSize,
    eligible: eligibleRead,
    cards: cardItems,
    cardsPending: cardsRead.isFetching ?? false,
  })
  const rollPool = committedPool.pool
  const pool = useMemo(
    () => committedPool.pool.filter(
      (thread) =>
        !state.isRatingView || thread.id !== (state.selectedThreadId ? Number(state.selectedThreadId) : null),
    ),
    [committedPool.pool, state.isRatingView, state.selectedThreadId],
  )
  const retryPoolRefresh = useCallback(() => {
    void refetchRollPool()
  }, [refetchRollPool])
  // The committed rate response seeds this cache, so the idle strip renders
  // the saved rating and updated stats without a second GET (#2720).
  // Pool reason and last_read come from scoped resources.
  // Reader-context is queried internally by useRollLastRead for the strip's
  // canonical series stats; the strip shows the most recent rate's
  // roll_reconciliation.last_read, never a server snapshot.
  const lastRead = useRollLastRead(null)
  const lastReadKey = lastRead
    ? `${lastRead.lastRead.issue_id ?? 'none'}:${lastRead.lastRead.read_at ?? ''}`
    : null
  const [dismissedLastReadKey, setDismissedLastReadKey] = useState<string | null>(null)
  const showLastRead = lastRead != null && lastReadKey !== dismissedLastReadKey

  const handleBackToQueue = useCallback(() => {
    // Leaving for the queue is navigation, not resolution (issue #3761): the
    // browser pending selection stays in partitioned local storage (#6493),
    // so the unresolved selection is still there when the reader comes back.
    navigate('/queue')
  }, [navigate])

  const setDieMutation = useSetDie()
  const resetDiceMutation = useResetDice()
  const rollMutation = useRoll()
  const rerollMutation = useReroll()
  const snoozeMutation = useSnooze()
  const moveToFrontMutation = useMoveToFront()
  const moveToBackMutation = useMoveToBack()
  const unsnoozeMutation = useUnsnooze()
  const shuffleQueueMutation = useShuffleQueue()
  // The liked line is read by the rating panel, never by Roll's mount.
  const rateMutation = useRate({ likedThresholdEnabled: state.isRatingView })
  const { setRestoreAction, clearRestoreAction } = useBugReportRestore()
  const { showToast } = useToast()

  // Retrying a failed refresh must never repeat the committed snooze.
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

  const [resetDiceError, setResetDiceError] = useState('')

  const handleResetDice = useCallback(async () => {
    setResetDiceError('')
    try {
      await resetDiceMutation.mutate()
      // Explicit Reset is one of only two unconditional clears (#6493); a
      // failed reset falls into the catch below and keeps the selection.
      pendingSelection.clear()
      // Reset is a dismissal, never a committed save (#7301), even if a
      // previous save attempt failed and left its intent behind.
      ratingExitIntentRef.current = 'dismissed'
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
  }, [resetDiceMutation, state, pendingSelection])

  // Pending-roll consumers (hydration, the die tap that re-opens a pending
  // roll, the pending-only snooze guard) read the browser-owned selection
  // (#6493), never a server pending pointer.
  useRollPendingSession({ state, pendingSelection: pendingSelection.selection, rollPool })

  const rating = useRollRating({
    state,
    rateMutation,
    refetchRollPool,
    pendingSelection,
    rollPool,
    coverUrl: ratingArtUrl,
    issueId: ratingIssueId,
  })

  // Only a committed save anchors the Roll stage instantly on exit (#7301):
  // the Rate workspace records why it closed, and the viewport consumes that
  // intent exactly once, when the workspace actually closes.
  const takeRatingExitIntent = useCallback((): RatingExitIntent => {
    const intent = ratingExitIntentRef.current
    ratingExitIntentRef.current = 'dismissed'
    return intent
  }, [])
  // A fresh Rate session never inherits the exit intent of an earlier one.
  useEffect(() => {
    if (rateWorkspaceOpen) ratingExitIntentRef.current = 'dismissed'
  }, [rateWorkspaceOpen])
  const { mainDieRef, ratingViewTopRef } = useRollViewport({
    isRatingView: rateWorkspaceOpen,
    takeExitIntent: takeRatingExitIntent,
  })

  const { reducedMotion, settleSignal: rollSettleSignal, settleDie, resetSettleSignal } =
    useRollDieMedia()

  const enterRatingViewFromRoll = useCallback(
    async (
      threadId: number | null,
      result?: number | null,
      metadata?: ThreadMetadata | null,
    ) => {
      await rating.enterRatingView(threadId, result, metadata)
    },
    [rating],
  )

  // Entering the rating view unmounts the die that held keyboard focus,
  // which drops focus to document.body and forces a keyboard user to re-tab
  // through the whole shell to reach the result. The rating region owns the
  // restore, so every entry path (roll, skip, read, stale read, recovery, and
  // pending-session hydration) is covered by one effect instead of a
  // per-caller timer (#3147).
  useEffect(() => {
    if (!rateWorkspaceOpen) return
    ratingViewTopRef.current?.focus()
  }, [rateWorkspaceOpen, manualReadOpen, ratingViewTopRef])

  const snooze = useRollSnooze({
    state,
    snoozeMutation,
    rerollMutation: rollMutation,
    unsnoozeMutation,
    enterRatingView: rating.enterRatingView,
    pendingSelection,
    refetchRollPool,
    onRefreshFailed: reportSnoozeRefreshFailed,
  })

  // Reroll reads the committed die through a ref: its winner may sit on a face
  // the pre-command plan never had (#7387).
  const committedDieRef = useRef<{ faceArt: DiceFaceArt[]; sides: number }>({ faceArt: [], sides: 6 })

  const actions = useRollActions({
    state,
    pendingSelection,
    navigate,
    mutations: {
      setDieMutation,
      rollMutation,
      rerollMutation,
      snoozeMutation,
      moveToFrontMutation,
      moveToBackMutation,
      unsnoozeMutation,
      shuffleQueueMutation,
    },
    refetchRollPool,
    enterRatingView: enterRatingViewFromRoll,
    onSnoozeRefreshFailed: reportSnoozeRefreshFailed,
    onSeriesSnoozed: (id, comic) => showToast(`${comic} snoozed until tomorrow.`, 'info', {
      label: 'Undo', onClick: () => { void snooze.handleUnsnooze(id) },
    }),
    getFaceArt: () => committedDieRef.current.faceArt,
    getDieSides: () => committedDieRef.current.sides,
    getPoolSize: () => pool.length,
    reducedMotion,
  })

  const modals = useRollModals({
    state,
    setRestoreAction,
    clearRestoreAction,
  })

  // The shuffle confirmation has to name the whole-queue blast radius, so the
  // authoritative active-series total is fetched while the confirmation is
  // actually open.
  const activeSeriesCount = useActiveSeriesCount(state.isShuffleOpen)

  const { handleSetCurrentIssue } = useRollPageHandlers({
    state,
    rating,
    refetchRollPool,
  })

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
    rerollMutation,
    rerollInFlight: actions.rerollPresentation != null,
    onReroll: (threadId) => {
      resetSettleSignal()
      return actions.handleReroll(threadId)
    },
    onResetDice: () => state.setIsDieModalOpen(true),
    ratingViewTopRef,
  })
  const transitionedRatingViewData = withExitTransition(ratingViewData, (intent) => {
    ratingExitIntentRef.current = intent
    transition.noteRatingExit(effectiveSettleSignal ?? {
      face: Math.max(1, Math.min(state.rolledResult ?? 1, displayDie)),
      issueId: ratingIssueId,
      threadId: state.selectedThreadId != null ? Number(state.selectedThreadId) : null,
    })
    resetSettleSignal()
  })

  // Snoozed series chips: browser cookie ids plus threads API for titles and covers.
  // The browser-owned snooze cookie holds thread ids; the threads API provides
  // titles and cover URLs from the queued series projection.
  const snoozedThreadIds = readRollSnoozes()
  const snoozedCoverQuery = useQuery({
    queryKey: queryKeys.roll.snoozedSeriesCovers(snoozedThreadIds),
    queryFn: () => resolveSnoozedSeriesCovers(snoozedThreadIds, queryClient),
    enabled: snoozedThreadIds.length > 0 && !state.isRatingView,
    // Reopening after mapping corrections must never retain a stale cover.
    staleTime: 0,
  })
  // Transform snoozed series info to the format expected by ThreadPool.
  // snoozedThreads provides title for each chip; snoozedCovers provides the thumbnail.
  const snoozedThreads: Array<{ id: number; title: string }> = useMemo(() => {
    const data = snoozedCoverQuery.data
    if (!data) return []
    return Object.entries(data).map(([id, info]) => ({
      id: Number(id),
      title: info.title,
    }))
  }, [snoozedCoverQuery.data])
  const snoozedCovers = useMemo<Record<number, string | null> | undefined>(() => {
    const data = snoozedCoverQuery.data
    if (!data) return undefined
    return Object.fromEntries(
      Object.entries(data).map(([id, info]) => [Number(id), info.coverUrl]),
    )
  }, [snoozedCoverQuery.data])
  const snoozedCount = Math.max(snoozedThreads.length, snoozedThreadIds.length)
  // Derived die drives the pool cutoff and 3D model; scoped-only with a d6
  // default (see `resolveRollSelectedDie` above).
  const effectiveDie = selectedDie
  const displayDie = isDiceSide(effectiveDie) ? effectiveDie : 6
  // The 3D faces use the same one-based pool order and bounded card projection
  // as the existing board. Missing cards stay honest; issue 0 is preserved.
  // When the committed read carries the authoritative typed face plan (#6791),
  // it wins: action faces paint exactly where the server planned them, and the
  // pool-only projection remains the fallback for reads without a plan (#6793).
  const dieFaceArt = useMemo<DiceFaceArt[]>(() => {
    const cardByIssueId = new Map(cardItems.map((card) => [card.issue_id, card]))
    const plan = committedPool.facePlan
    if (plan && plan.die === displayDie) {
      return diceFaceArtFromPlan(plan, rollPool, cardByIssueId)
    }
    return pool.slice(0, displayDie).map((thread, index) => {
      const issueId = thread.issue_id ?? null
      const card = issueId == null ? undefined : cardByIssueId.get(issueId)
      const issueNumber = thread.issue_number ?? card?.display_issue_number ?? card?.issue_number ?? '?'
      return {
        face: index + 1,
        issueId,
        threadId: thread.id,
        coverUrl: card?.cover_image_url ?? null,
        identityLabel: `${thread.title} #${issueNumber}`,
      }
    })
  }, [pool, rollPool, committedPool.facePlan, displayDie, cardItems])
  committedDieRef.current = { faceArt: dieFaceArt, sides: displayDie }
  // The renderer's settle drives Rate presentation, not the domain mutation.
  const effectiveSettleSignal = resolveSettleSignal(rollSettleSignal, state.isRatingView, actions.spin)
  const transition = useRateTransition({
    reducedMotion,
    isRatingView: state.isRatingView,
    pool: pool,
    faceArt: actions.rerollPresentation?.faceArt ?? dieFaceArt,
    onSettledEnter: (token, face) => actions.revealResolvedSettle(token, face),
  })

  // Rolled state is derived from the pending roll; clearing it resets the die.
  const hasRolled = state.rolledResult != null
  const winner = state.isRatingView && !state.isRolling && hasRolled ? state.activeRatingThread : null
  const winnerIssue = winner?.issue_number ?? winner?.next_issue_number
  // Roll in flight or settled pick not yet revealed: gate heavy Roll reads (#7491).
  const rollPending = state.isRolling || actions.rerollPresentation != null
  // Roll again plays on the first roll's full-size stage (#7494): the result
  // stays mounted but hidden and inert, so none of its controls stay live.
  const rerollStageOpen = actions.rerollPresentation != null
  const workspaceShown = rateWorkspaceOpen && !rerollStageOpen
 
  const rollLoadError = eligibleRead.error ?? dieStateError
  const rollLoadStatus = getApiErrorStatus(rollLoadError)
  // First load gates on the pool read, not the die read: the die is
  // render-derived with a d6 default while die-state settles (#4768), so
  // waiting for it would replace a known die with a loading surface. Until the
  // pool read answers, the count is unknown, so render the loading surface
  // instead of a fabricated empty pool (#7626). A refetch keeps its data (and
  // is not pending), so this never hides the page while a snooze or die write
  // refreshes it.
  const rollIsLoading =
    scopedEligibleIssueIds == null &&
    !eligibleRead.isError &&
    (eligibleRead.isPending || isDieStateLoading)
  if (rollIsLoading) {
    return (
      <RollLoading
        isRetrying={eligibleRead.isFetching && eligibleRead.failureCount > 0}
        onRetry={() => refetchRollPool()}
      />
    )
  }

  // Session Error is for a page with no Roll state at all, or an expired
  // session. A failed refetch over cached state stays on the page; a 404 keeps
  // the scoped-resource Roll page alive (see `RollSessionError`).
  // The authoritative ladder's top die, falling back to the static ladder
  // while die-state settles (the same rule the size selector uses).
  const maxLadderDie = (scopedDieState?.ladder?.length ? scopedDieState.ladder : DICE_LADDER).at(-1)
  const hasRollState = scopedEligibleIssueIds != null || scopedDieState != null
  if (
    rollLoadStatus === 401 ||
    (!hasRollState && (eligibleRead.isError || isDieStateError) && rollLoadStatus !== 404)
  ) {
    return (
      <RollSessionError
        errorDetail={getApiErrorDetail(rollLoadError)}
        status={rollLoadStatus}
        onRetry={() => refetchRollPool()}
        onLogin={() => navigate('/login')}
      />
    )
  }

  return (
    // The shell owns the content box (dynamic viewport minus bottom nav and
    // safe-area insets), so Roll fills it instead of guessing a remainder.
    // Below `md` the page itself scrolls: a nested mobile scroll box would clip
    // the rating actions (#2919), so the bounded-height overflow starts at `md`.
    <div className="roll-workspace-scroll flex min-h-0 flex-1 flex-col md:h-[calc(100dvh-3rem)] md:overflow-y-auto">
      <p className="sr-only" role="status" aria-atomic="true" data-testid="roll-winner-announcement">{rerollStageOpen ? 'Rolling…' : winner ? `Rolled ${winner.title}${winnerIssue != null && winnerIssue !== '' ? ` #${winnerIssue}` : ''}` : ''}</p>
      {!manualReadOpen && <RollHeader
        currentDie={selectedDie}
        pool={pool}
        isRatingView={workspaceShown}
        manualRead={manualReadOpen}
        setDiePending={setDieMutation.isPending}
        onSetDie={actions.handleSetDie}
        onOpenOverride={modals.openOverrideModal}
        onOpenDieModal={() => state.setIsDieModalOpen(true)}
        onShuffle={actions.handleShufflePool}
        shufflePending={shuffleQueueMutation.isPending}
        onBackToQueue={handleBackToQueue}
        dieState={scopedDieState ?? null}
        filters={<RollTagFiltersBar />}
      />}

      <ReadingModeLauncher />

      {/* No top padding while neutral (#6941): the graph card owns its own
          spacing when it renders, and the error notice carries its padding
          only while a message is showing, so an empty wrapper never reserves
          vertical space above the dice stage. */}
      <div className="px-4 empty:hidden md:px-6">
        <RollGraphProblemCard eligible={eligibleRead} />
        {!rateWorkspaceOpen && state.errorMessage && (
          <RollErrorNotice
            message={state.errorMessage}
            className="pt-2 md:pt-4"
            onResetDice={() => { void handleResetDice() }}
          />
        )}
      </div>

      <div className={`flex flex-col ${workspaceShown ? 'shrink-0' : 'flex-1 min-h-0'}`}>
        {/* Rating mode is a page-level composition, not one giant generic
            rounded panel: the workspace keeps its own region framing and the
            comic art supplies the visual emphasis (issues #2712, #6043). */}
        <div
          data-testid="roll-workspace"
          data-roll-settled-face={effectiveSettleSignal?.face ?? undefined}
          data-roll-settled-issue-id={effectiveSettleSignal != null ? String(effectiveSettleSignal.issueId ?? '') : undefined}
          data-roll-settled-thread-id={effectiveSettleSignal != null ? String(effectiveSettleSignal.threadId ?? '') : undefined}
          data-roll-transition-stage={transition.stage}
          data-roll-reverse-face={transition.reverseTargetFace ?? undefined}
          className={`flex flex-col relative ${workspaceShown ? 'shrink-0' : 'min-h-0 flex-1 md:surface-panel md:rounded-xl'}`}
        >
          {state.isRatingView && !manualReadOpen && !rerollStageOpen ? (
            <RateCoverBackdrop
              originalUrl={ratingFullArtUrl}
              warmUrl={transition.warmCover}
              originalReady={transition.originalReady}
              showSpinner={transition.warmCover == null && transition.flight == null}
              transitionDurationMs={transition.warmCover != null ? 0 : 120}
              onOriginalLoad={transition.markOriginalReady}
            />
          ) : null}
          {state.isRatingView && !manualReadOpen && !rerollStageOpen && transition.flight ? (
            <CoverFlight
              flight={transition.flight}
              resolveTarget={readRateRect}
              onDone={transition.finishFlight}
            />
          ) : null}
          <div className={`flex flex-col ${workspaceShown ? 'shrink-0' : 'min-h-0 flex-1'}`}>
            {manualReadOpen && state.selectedThread ? (
              <div ref={ratingViewTopRef} tabIndex={-1} className="roll-rate-stage" data-testid="manual-rating-workspace">
                <DirectReadIssuePanel
                  showPrediction
                  key={state.selectedThread.id}
                  threadId={state.selectedThread.id}
                  threadTitle={state.selectedThread.title}
                  preferredIssueId={state.selectedThread.issue_id}
                  onCancel={() => state.setIsDirectReadOpen(false)}
                  renderEditor={(issue, card, setBusy) => (
                    <ManualRatingView
                      key={issue.id}
                      issue={issue}
                      card={card}
                      threadTitle={state.selectedThread?.title ?? ''}
                      currentDie={selectedDie}
                      onClose={() => state.setIsDirectReadOpen(false)}
                      onBusy={setBusy} embedded
                      onSaved={(savedIssueId) => {
                        // A direct read clears the pending selection only for
                        // the exact pending issue (#6493); unrelated saves keep it.
                        pendingSelection.clearForIssue(savedIssueId)
                      }}
                    />
                  )}
                  onMigrate={() => {
                    if (!state.selectedThread) return
                    directMigrationRef.current = true
                    // MigrationDialog reads only id/title. These other RatingThread
                    // fields are placeholders, never handed to the Roll rating flow.
                    state.setThreadToMigrate({
                      id: state.selectedThread.id,
                      title: state.selectedThread.title,
                      issues_remaining: 0,
                      queue_position: 0,
                      total_issues: null,
                      reading_progress: null,
                      issue_id: state.selectedThread.issue_id ?? null,
                      issue_number: state.selectedThread.issue_number ?? null,
                      next_issue_id: null,
                      next_issue_number: null,
                      last_rolled_result: null,
                    })
                    state.setIsDirectReadOpen(false)
                    state.setShowMigrationDialog(true)
                  }}
                />
              </div>
            ) : state.isRatingView ? (
              <div className="roll-rate-stage" data-testid="roll-rate-stage" hidden={rerollStageOpen} inert={rerollStageOpen}>
                {/* #6671: on phones the winning cover owns the one Back to
                    queue action, over the art where #6663 can put a scrim
                    behind it. Absolute placement keeps the artwork rectangle
                    untouched, and `md:hidden` hands the action back to the
                    header at the desktop breakpoint, so exactly one control
                    is exposed at any width. */}
                <button
                  type="button"
                  onClick={handleBackToQueue}
                  data-testid="roll-rate-back-to-queue"
                  className={`absolute left-3 top-3 z-20 flex ${ROLL_BACK_ACTION_CLASSES} md:hidden`}
                >
                  <span aria-hidden="true" className="text-xs">
                    &larr;
                  </span>
                  Go to My Comics
                </button>
                <RatingView pending={pendingSelection.selection} data={{ ...transitionedRatingViewData, onReroll: ratingViewData.onReroll }} coverUrl={ratingArtUrl} phoneBackClearance onOpenOverride={modals.openOverrideModal} rollPending={rollPending} />
              </div>
            ) : null}

            {!rateWorkspaceOpen && lastRead != null && showLastRead && (
              <FloatingPanel
                isOpen={showLastRead}
                title="Last read"
                onClose={() => setDismissedLastReadKey(lastReadKey)}
                data-testid="last-read-floating-panel"
              >
                <LastReadStrip
                  view={lastRead}
                  onDismiss={() => setDismissedLastReadKey(lastReadKey)}
                  onRollAgain={() => actions.handleRoll()}
                  embedded
                />
              </FloatingPanel>
            )}
            {!rateWorkspaceOpen && lastRead == null && rating.lastRated != null && (
              <FloatingPanel
                isOpen={rating.lastRated != null}
                title="Just rated"
                onClose={rating.clearLastRated}
                data-testid="post-rate-floating-panel"
              >
                <PostRateCopyPrompt
                  reference={rating.lastRated}
                  onDismiss={rating.clearLastRated}
                  embedded
                />
              </FloatingPanel>
            )}

            {!manualReadOpen && <ThreadPool
              ownerId={pendingUserId ?? 0}
              pool={pool}
              dieSize={dieSize}
              actionFaceCount={committedPool.facePlan?.die === displayDie ? countActionFaces(committedPool.facePlan) : 0}
              maxDie={maxLadderDie}
              isRatingView={state.isRatingView && !rerollStageOpen}
              selectedThreadId={state.selectedThreadId}
              candidatesTriggerRef={candidatesTriggerRef}
              candidatesOpen={state.openLayers.includes('candidates')}
              onOpenCandidates={() => state.openLayer('candidates')}
              onCloseCandidates={() => state.closeLayer('candidates')}
              // Empty-pool explanation migration (#4719): server-computed reason is authoritative once settled.
              emptyPoolReason={poolReason}
              blockedRecovery={poolReason === 'all_blocked' ? <BlockedPoolRecovery {...blockedPoolRecovery} /> : null}
              filteredOutAction={<RollTagFiltersClearButton />}
              snoozedThreads={snoozedThreads}
              snoozedCovers={snoozedCovers}
              snoozedCount={snoozedCount}
              poolStatus={actions.rerollPresentation ? 'updating' : committedPool.status}
              lastKnownPoolCount={committedPool.knownCount}
              onRetryPool={retryPoolRefresh}
              browserSnoozedThreadIds={browserSnoozedThreadIds}
              issueCards={scopedIssueCards ?? null}
              snoozedExpanded={state.snoozedExpanded}
              onThreadClick={actions.handleThreadClick}
              onUnsnooze={snooze.handleUnsnooze}
              onToggleSnoozed={() => state.setSnoozedExpanded(!state.snoozedExpanded)}
              unsnoozeIsPending={false}
              onResetDice={handleResetDice}
              resetDicePending={resetDiceMutation.isPending}
              resetDiceError={resetDiceError}
              presentation={{
                isRolling: state.isRolling,
                dieSlot: (() => {
                  const anim = actions.selectionAnimation
                  const nonDieAnim = state.isRolling && anim != null && anim.id !== 'die' ? anim.id : null
                  if (nonDieAnim) {
                    return (
                      <SelectionAnimationPlaceholder
                        animation={nonDieAnim}
                        isRolling={state.isRolling}
                      />
                    )
                  }
                  return (
                    <RollDiceButton
                      // A count that is still loading is not a reason to disable
                      // the one Roll action (#7626): the offer is authoritative,
                      // and only a presentation transition in progress blocks it.
                      disabled={transition.stage === 'settled'}
                      sides={actions.rerollPresentation?.sides ?? displayDie}
                      value={Math.max(1, Math.min(state.rolledResult ?? 1, actions.rerollPresentation?.sides ?? displayDie))}
                      isRolling={state.isRolling}
                      hasRolled={hasRolled}
                      dieRef={mainDieRef}
                      faceArt={actions.rerollPresentation ? actions.rerollPresentation.faceArt : dieFaceArt}
                      spin={actions.spin}
                      launch={actions.launch}
                      onSettled={(token, face) => {
                        // Only the resolving landing opens Rate; intermediate landings advance in place (#6793).
                        if (!actions.isResolvingSettle(token)) {
                          actions.handleSettled(token, face)
                          return
                        }
                        // Stop "Rolling…" now so the settled face is readable before reveal (#7388).
                        // Rejected settles (wrong token/face or superseded sequence) must not start pause/reveal.
                        if (!actions.acknowledgeResolvedSettle(token, face)) return
                        const { issueId = null, threadId = null } = actions.spin ?? {}
                        const signal = { face, issueId, threadId }
                        settleDie(signal)
                        transition.beginSettledPresentation(token, face, signal)
                      }}
                      reducedMotion={reducedMotion}
                      presentationFace={transition.reverseTargetFace}
                      announcement={actions.landingAnnouncement}
                      onRetry={actions.retryLateRoll}
                      onRoll={(launch) => {
                        resetSettleSignal()
                        actions.handleRoll(launch)
                      }}
                    />
                  )
                })(),
              }}
            />}
          </div>

          {transition.reverseFlight ? (
            <CoverFlight
              flight={transition.reverseFlight}
              direction="reverse"
              onDone={transition.finishReverse}
            />
          ) : null}
        </div>
        <DataSourceCredit className="mt-4 pb-2" sources={[comicVineSource(poolRatingCard?.has_confirmed_identity ? poolRatingCard.comicvine_issue_id : null)]} />
        <div id="explosion-layer" className="explosion-wrap"></div>
        <RollModals
          showMigrationDialog={state.showMigrationDialog}
          threadToMigrate={state.threadToMigrate}
          onMigrationComplete={(thread: Thread) => { if (closeDirectMigration(() => { void invalidateDirectReadIssueSelection(queryClient, thread.id) })) return; rating.handleMigrationComplete(thread) }}
          onMigrationSkip={() => { if (closeDirectMigration()) return; rating.handleMigrationSkip() }}
          onMigrationClose={() => { if (closeDirectMigration()) return; rating.handleMigrationClose() }}
          showSimpleMigration={state.showSimpleMigration}
          activeRatingThread={state.activeRatingThread}
          onSimpleMigrationComplete={(issueNumber) => { rating.handleSimpleMigrationComplete(issueNumber, ratingIssueId) }}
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
          candidateCards={scopedIssueCards?.items ?? null}
          pendingThreadId={pendingSelection.selection?.threadId ?? null}
          onCloseActionSheet={() => state.setIsActionSheetOpen(false)}
          onActionDone={() => state.closeLayer('sheet', { closeCandidates: true })}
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
          seriesCount={activeSeriesCount}
        />
      </div>
    </div>
  )
}
