import { useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { queryKeys } from '../../query/queryKeys'
import ImageWithLoading from '../../components/ImageWithLoading'
import { ExclamationTriangleIcon } from '@heroicons/react/24/outline'
import { useRollBootstrap } from '../../hooks/useRollBootstrap'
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
  useUnsnooze,
  useSetDie,
} from '../../hooks/useRoll'
import { AuthContext } from '../../contexts/AuthContext'
import { useRollPendingSelectionController } from '../../state/rollPendingSelection'
import { useSnooze } from '../../hooks/useSnooze'
import { useMoveToBack, useMoveToFront, useShuffleQueue, useActiveSeriesCount } from '../../hooks/useQueue'
import { useRate } from '../../hooks'
import { getApiErrorDetail, getApiErrorStatus } from '../../utils/apiError'
import { isDiceSide } from '../../components/diceTypes'
import type { DiceFaceArt } from '../../components/diceTypes'
import { readRollSnoozes } from '../../services/api-roll'
import type { Thread } from '../../types'
import type { ThreadMetadata } from './types'
import { useRollPageState } from './useRollPageState'
import { useRollBootstrapSync } from './useRollBootstrapSync'
import { useRollPendingSession } from './useRollPendingSession'
import { useRollRating } from './useRollRating'
import { useRollSnooze } from './useRollSnooze'
import { useRollActions } from './useRollActions'
import { useRollModals } from './useRollModals'
import { useRollViewport } from './useRollViewport'
import { useRollDieMedia } from './useRollDieMedia'
import { useRatingView } from './useRatingView'
import { RatingView } from './components/RatingView'
import { ManualRatingView } from './components/ManualRatingView'
import { DirectReadIssuePanel } from '../../components/DirectReadIssuePanel'
import { PostRateCopyPrompt } from './components/PostRateCopyPrompt'
import { LastReadStrip } from './components/LastReadStrip'
import { useRollLastRead } from '../../hooks/useRollLastRead'
import { useSnapshots, useUndo } from '../../hooks/useUndo'
import { useToast } from '../../contexts/useToast'
import { invalidateAfterRollDieModeUpdate, invalidateDirectReadIssueSelection, invalidateRollBootstrapOnNavigation } from '../../query/cacheEffects'
import { resolveRollSelectedDie } from './selectedDie'
import {
  useCommittedRollWriteAt,
  useIsRollBootstrapCurrent,
  useRollCommittedPool,
  useRollSilentRefreshAt,
} from './useRollCommittedPool'
import { ThreadPool } from './components/ThreadPool'
import { BlockedPoolRecovery } from './components/BlockedPoolRecovery'
import { useBlockedPoolRecovery } from './useBlockedPoolRecovery'
import { resolveSnoozedSeriesCovers } from './resolveSnoozedSeriesCovers'
import { RollHeader } from './components/RollHeader'
import { RollFooter } from './components/RollFooter'
import { RollModals } from './components/RollModals'
import { CoverFlight } from './components/CoverFlight'
import { resolveSettleSignal, withExitTransition } from './rateTransition'
import { useRateTransition } from './useRateTransition'
import { useRollPageHandlers } from './useRollPageHandlers'
import { RollDiceButton } from './components/RollDiceButton'
import ReadingModeLauncher from '../../components/ReadingModeLauncher'
import { ReadingGraphProblemCard } from '../../components/ReadingGraphProblemCard'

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
  const manualReadOpen = state.isDirectReadOpen && state.selectedThread != null
  const rateWorkspaceOpen = state.isRatingView || manualReadOpen
  const navigate = useNavigate()
  const queryClient = useQueryClient()
  // Manual issue-tracking setup is not a random Roll offer migration.
  // Keep its completion in the direct issue card, not the Roll rating workspace.
  const directMigrationRef = useRef(false)
  // The candidates trigger is the stable Roll control a direct read is reached
  // from; the actual opener lives in an action-sheet Modal that unmounts.
  const candidatesTriggerRef = useRef<HTMLButtonElement>(null)

  const {
    data: bootstrap,
    refetch: refetchBootstrap,
    isPending: isBootstrapLoading,
    isError: isBootstrapError,
    error: bootstrapError,
    isRetrying: isBootstrapRetrying,
  } = useRollBootstrap()

  // Browser-owned pending selection (#6493): partitioned by the signed-in
  // user's id (auth identity first, Bootstrap's user id while auth settles).
  // The store falls back to a pre-auth partition only until an id is known,
  // so a logout/account switch never surfaces another reader's selection.
  const auth = useContext(AuthContext)
  const pendingUserId = auth?.user?.id ?? bootstrap?.user_id ?? null
  const pendingSelection = useRollPendingSelectionController(pendingUserId)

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
  // All-blocked empty state (#6156): name the first readable comic and its
  // blocker from one bounded Queue page and boundary batch, only while blocked.
  const poolReason = scopedEligibleIssueIds?.pool_reason
  const blockedPoolRecovery = useBlockedPoolRecovery(poolReason === 'all_blocked')

  // Issue-card surface migration (#4719): enrich the visible eligible batch
  // from one bounded scoped read. Cards are authoritative for the fields they
  // carry; bootstrap remains the fallback while this query settles or fails.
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

  // The committed rate response seeds this cache, so the idle strip renders
  // the saved rating and updated stats without a second GET (#2720).
  // Pool reason and last_read come from scoped resources, not bootstrap.
  // Reader-context is queried internally by useRollLastRead for the strip's
  // canonical series stats; the strip shows the most recent rate's
  // roll_reconciliation.last_read, never bootstrap's snapshot.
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
    // Mark the bootstrap cache stale so the next active use (returning to
    // Roll) refetches instead of replaying a snapshot captured before the roll.
    void invalidateRollBootstrapOnNavigation(queryClient)
    navigate('/queue')
  }, [navigate, queryClient])

  const setDieMutation = useSetDie()
  const resetDiceMutation = useResetDice()
  const rollMutation = useRoll()
  const snoozeMutation = useSnooze()
  const moveToFrontMutation = useMoveToFront()
  const moveToBackMutation = useMoveToBack()
  const unsnoozeMutation = useUnsnooze()
  const shuffleQueueMutation = useShuffleQueue()
  const rateMutation = useRate()
  const { setRestoreAction, clearRestoreAction } = useBugReportRestore()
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
      // Explicit Reset is one of only two unconditional clears (#6493); a
      // failed reset falls into the catch below and keeps the selection.
      pendingSelection.clear()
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

  const rollPool = useMemo(() => bootstrap?.roll_pool ?? [], [bootstrap?.roll_pool])

  // A bootstrap fetched before the latest committed write (a failed refetch
  // keeps it cached) still names the pre-write pending offer. It must never
  // re-open that offer over the committed winner, so only a current bootstrap
  // hydrates the pending roll (#6029).
  const committedWriteAt = useCommittedRollWriteAt()
  const bootstrapIsCurrent = useIsRollBootstrapCurrent(committedWriteAt)
  // Pending-roll consumers (hydration, the die tap that re-opens a pending
  // roll, the pending-only snooze guard) read the browser-owned selection
  // (#6493), never the Bootstrap pending fields.
  useRollPendingSession({ state, pendingSelection: pendingSelection.selection, rollPool })

  const rating = useRollRating({
    state,
    rateMutation,
    refetchBootstrap,
    pendingSelection,
    rollPool,
    coverUrl: ratingArtUrl,
    issueId: ratingIssueId,
  })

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
    isRatingView: rateWorkspaceOpen,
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

  // A direct read opens from the candidates action sheet, whose Modal unmounts
  // with the reading stage and leaves focus on document.body. The candidates
  // trigger is the stable Roll control for that entry path, so returning to it
  // keeps a keyboard reader in place (#6641 acceptance). The trigger only
  // remounts after the panel closes, so this runs on the transition out.
  const manualReadWasOpenRef = useRef(false)
  useEffect(() => {
    if (manualReadOpen) {
      manualReadWasOpenRef.current = true
      return
    }
    if (!manualReadWasOpenRef.current) return
    manualReadWasOpenRef.current = false
    candidatesTriggerRef.current?.focus()
  }, [manualReadOpen])

  const snooze = useRollSnooze({
    state,
    snoozeMutation,
    rerollMutation: rollMutation,
    unsnoozeMutation,
    enterRatingView: rating.enterRatingView,
    pendingSelection,
    refetchBootstrap,
    onRefreshFailed: reportSnoozeRefreshFailed,
  })

  const actions = useRollActions({
    state,
    bootstrap,
    pendingSelection,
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
    onSnoozeRefreshFailed: reportSnoozeRefreshFailed,
    getFaceArt: () => dieFaceArt,
    getDieSides: () => displayDie,
    reducedMotion,
  })

  const modals = useRollModals({
    state,
    bootstrap,
    setRestoreAction,
    clearRestoreAction,
  })

  // The shuffle confirmation has to name the whole-queue blast radius, and the
  // Roll bootstrap only carries the die-sized roll_pool, so the authoritative
  // active-series total is fetched while the confirmation is actually open.
  const activeSeriesCount = useActiveSeriesCount(state.isShuffleOpen)

  const { handleSetCurrentIssue, handleUndoRating } = useRollPageHandlers({
    state,
    bootstrap,
    rating,
    refetchBootstrap,
    refetchUndoSnapshots,
    undo,
    queryClient,
    showToast,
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
    rerollMutation: rollMutation,
    onReroll: snooze.handleReroll,
    onResetDice: () => state.setIsDieModalOpen(true),
    ratingViewTopRef,
  })

  const transitionedRatingViewData = withExitTransition(ratingViewData, () => {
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
    if (data) {
      return Object.entries(data).map(([id, info]) => ({
        id: Number(id),
        title: info.title,
      }))
    }
    // Keep the manual picker usable while the scoped query loads or if the
    // threads list is offline; the scoped data wins as soon as it resolves.
    return bootstrap?.snoozed_threads ?? []
  }, [snoozedCoverQuery.data, bootstrap])
  const snoozedCovers = useMemo<Record<number, string | null> | undefined>(() => {
    const data = snoozedCoverQuery.data
    if (!data) return undefined
    return Object.fromEntries(
      Object.entries(data).map(([id, info]) => [Number(id), info.coverUrl]),
    )
  }, [snoozedCoverQuery.data])
  // Derived die drives the pool cutoff and 3D model; scoped-only with a d6
  // default (see `resolveRollSelectedDie` above).
  const effectiveDie = selectedDie
  const dieSize = effectiveDie || 6
  // The card projection is the single bounded source for the board, the Rate
  // art and the die faces. Keep its identity stable across renders: Dice3D's
  // face art is derived from it and must not be rebuilt on unrelated updates.
  const cardItems = useMemo(() => scopedIssueCards?.items ?? [], [scopedIssueCards?.items])
  // One projection for the board, gallery, header count and offset badge: the
  // committed pool from a read fetched after the latest committed die write,
  // or an explicit updating/unavailable state - never a mix of a fresh and a
  // stale read (#6029).
  const committedPool = useRollCommittedPool({
    bootstrapPool: rollPool,
    bootstrapIsError: isBootstrapError,
    bootstrapIsCurrent,
    committedWriteAt,
    silentRefreshAt: useRollSilentRefreshAt(),
    committedDie: dieSize,
    eligible: eligibleRead,
    cards: cardItems,
    cardsPending: cardsRead.isFetching ?? false,
  })
  // The Rating view hides its own thread from the die faces. Memoize the
  // filtered pool so a parent render cannot hand Dice3D a fresh array (#6086).
  const pool = useMemo(
    () => committedPool.pool.filter(
      (thread) =>
        !state.isRatingView || thread.id !== (state.selectedThreadId ? Number(state.selectedThreadId) : null),
    ),
    [committedPool.pool, state.isRatingView, state.selectedThreadId],
  )
  // Refresh-only recovery: refetch the Roll reads, never repeat a write.
  const retryPoolRefresh = useCallback(() => {
    void invalidateAfterRollDieModeUpdate(queryClient)
  }, [queryClient])
  const displayDie = isDiceSide(effectiveDie) ? effectiveDie : 6
  // The 3D faces use the same one-based pool order and bounded card projection
  // as the existing board. Missing cards stay honest; issue 0 is preserved.
  const dieFaceArt = useMemo<DiceFaceArt[]>(() => {
    const cardByIssueId = new Map(cardItems.map((card) => [card.issue_id, card]))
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
  }, [pool, displayDie, cardItems])
  // Presentation-only bridge from the renderer's authoritative settle to Rate
  // and back. It observes actions; it never owns or delays a domain mutation.
  const effectiveSettleSignal = resolveSettleSignal(rollSettleSignal, state.isRatingView, actions.spin)
  const transition = useRateTransition({
    reducedMotion,
    isRatingView: state.isRatingView,
    pool: pool,
    faceArt: dieFaceArt,
    onSettledEnter: (token, face) => actions.handleSettled(token, face),
  })

  // Rolled state is derived from the pending roll itself, not tracked
  // separately. Clearing the pending roll (rate/snooze/cancel/reset-dice)
  // nulls `rolledResult`, so the die falls back to its idle state.
  const hasRolled = state.rolledResult != null
  const winner = state.isRatingView && !state.isRolling && hasRolled ? state.activeRatingThread : null
  const winnerIssue = winner?.issue_number ?? winner?.next_issue_number
 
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
              className="text-center text-sm text-[var(--theme-text-muted)]"
            >
              Still loading… your library is safe.
            </p>
            <button
              type="button"
              onClick={() => refetchBootstrap()}
              className="px-4 py-2 bg-[var(--theme-warning)]/20 border border-[var(--theme-warning)]/50 rounded-lg text-xs font-semibold text-[var(--theme-warning)] hover:bg-[var(--theme-warning)]/30 transition-colors"
            >
              Retry
            </button>
          </div>
        </div>
      )
    }
    return (
      <div className="text-center py-10 text-sm text-[var(--theme-text-muted)]">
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
          <ExclamationTriangleIcon className="mx-auto h-12 w-12 text-[var(--theme-warning)]" aria-hidden="true" />
          <h2 className="text-xl font-bold text-[var(--theme-text-primary)]">Session Error</h2>
          <p className="text-sm text-[var(--theme-text-muted)]">{errorDetail}</p>
          {status === 401 ? (
            <button
              onClick={() => navigate('/login')}
              className="px-4 py-2 bg-[var(--theme-warning)]/20 border border-[var(--theme-warning)]/50 rounded-lg text-xs font-semibold text-[var(--theme-warning)] hover:bg-[var(--theme-warning)]/30 transition-colors"
            >
              Go to Login
            </button>
          ) : (
            <button
              onClick={() => refetchBootstrap()}
              className="px-4 py-2 bg-[var(--theme-comic-accent)]/20 border border-[var(--theme-comic-accent)]/50 rounded-lg text-xs font-semibold text-[var(--theme-comic-accent)] hover:bg-[var(--theme-comic-accent)]/30 transition-colors"
            >
              Retry
            </button>
          )}
        </div>
      </div>
    )
  }

  return (
    // The shell owns the content box (dynamic viewport minus bottom nav and
    // safe-area insets), so Roll fills it instead of guessing a remainder.
    // Below `md` the page itself scrolls: a nested mobile scroll box would clip
    // the rating actions (#2919), so the bounded-height overflow starts at `md`.
    <div className="flex min-h-0 flex-1 flex-col md:h-[calc(100dvh-3rem)] md:overflow-y-auto">
      <p className="sr-only" role="status" aria-atomic="true" data-testid="roll-winner-announcement">{winner ? `Rolled ${winner.title}${winnerIssue != null && winnerIssue !== '' ? ` #${winnerIssue}` : ''}` : ''}</p>
      <RollHeader
        currentDie={selectedDie}
        dieSize={dieSize}
        // Pass bootstrap snoozed_threads for the counter, but API-fetched data for chips
        snoozedThreads={snoozedThreads}
        pool={pool}
        isRatingView={rateWorkspaceOpen}
        manualRead={manualReadOpen}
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

      <div className={`flex flex-col ${rateWorkspaceOpen ? 'shrink-0' : 'flex-1 min-h-0'}`}>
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
          className={`flex flex-col relative ${rateWorkspaceOpen ? 'shrink-0' : 'min-h-0 flex-1 md:surface-panel md:rounded-xl'}`}
        >
          {state.isRatingView && !manualReadOpen && ratingArtUrl ? (
            <div className="roll-rate-backdrop" aria-hidden="true">
              <div className="roll-rate-art">
                <ImageWithLoading
                  src={coverUrlForDisplay(ratingArtUrl, 'full') ?? ''}
                  alt=""
                  loading="eager"
                  className="roll-rate-art-image"
                />
              </div>
              <div className="roll-rate-scrim" />
            </div>
          ) : null}
          {state.isRatingView && !manualReadOpen && transition.flight ? (
            <CoverFlight flight={transition.flight} onDone={transition.finishFlight} />
          ) : null}
          <div className={`flex flex-col ${rateWorkspaceOpen ? 'shrink-0' : 'min-h-0 flex-1'}`}>
            {manualReadOpen && state.selectedThread ? (
              <div ref={ratingViewTopRef} tabIndex={-1} className="roll-rate-stage" data-testid="manual-rating-workspace">
                <DirectReadIssuePanel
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
                      onBusy={setBusy}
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
              <div
                className={`roll-rate-stage ${transition.flight ? 'roll-rate-stage-entering' : ''}`}
              >
                <RatingView data={transitionedRatingViewData} coverUrl={ratingArtUrl} />
              </div>
            ) : null}

            {!rateWorkspaceOpen &&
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

            {!manualReadOpen && <ThreadPool
              pool={pool}
              dieSize={dieSize}
              isRatingView={state.isRatingView}
              selectedThreadId={state.selectedThreadId}
              candidatesTriggerRef={candidatesTriggerRef}
              // Empty-pool explanation migration (#4719): the scoped eligible
              // resource carries the server-computed reason from the same
              // canonical eligibility inputs as bootstrap, so it is
              // authoritative once settled. Bootstrap remains the fallback while the scoped
              // query is pending or failed. The copy and CTA stay exactly the
              // same four-way variants `ThreadPool` already renders.
              emptyPoolReason={poolReason}
              blockedRecovery={poolReason === 'all_blocked' ? <BlockedPoolRecovery {...blockedPoolRecovery} /> : null}

              snoozedThreads={snoozedThreads}
              snoozedCovers={snoozedCovers}
              snoozedCount={bootstrap?.snoozed_count ?? snoozedThreads.length}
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
                    faceArt={dieFaceArt}
                    spin={actions.spin}
                    onSettled={(token, face) => {
                      const signal = {
                        face,
                        issueId: actions.spin?.issueId ?? null,
                        threadId: actions.spin?.threadId ?? null,
                      }
                      settleDie(signal)
                      transition.beginSettledPresentation(token, face, signal)
                    }}
                    reducedMotion={reducedMotion}
                    presentationFace={transition.reverseTargetFace}
                    onRoll={() => {
                      resetSettleSignal()
                      actions.handleRoll()
                    }}
                  />
                ),
              }}
            />}
          </div>

          {transition.reverseFlight ? (
            <CoverFlight
              flight={transition.reverseFlight}
              direction="reverse"
              onDone={transition.finishReverse}
            />
          ) : transition.stage === 'reversing' ? (
            <div className="roll-reverse-fade" data-testid="roll-reverse-fade" aria-hidden="true" />
          ) : null}
        </div>

        <div id="explosion-layer" className="explosion-wrap"></div>

        {rateWorkspaceOpen && <RollFooter />}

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
            state.setIsDirectReadOpen(true)
          }}
          onMigrationSkip={() => {
            if (!directMigrationRef.current) {
              rating.handleMigrationSkip()
              return
            }
            directMigrationRef.current = false
            state.setShowMigrationDialog(false)
            state.setThreadToMigrate(null)
            state.setIsDirectReadOpen(true)
          }}
          onMigrationClose={() => {
            if (!directMigrationRef.current) {
              rating.handleMigrationClose()
              return
            }
            directMigrationRef.current = false
            state.setShowMigrationDialog(false)
            state.setThreadToMigrate(null)
            state.setIsDirectReadOpen(true)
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
          candidateCards={scopedIssueCards?.items ?? null}
          pendingThreadId={pendingSelection.selection?.threadId ?? null}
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