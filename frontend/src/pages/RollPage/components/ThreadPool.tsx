import { useMemo, type ReactNode, type RefObject } from 'react'
import { useNavigate } from 'react-router-dom'
import { ComicIssueCover } from '../../../components/ComicIssueCard'
import { ROLL_COVER_SIZE } from '../../../utils/coverImageSource'
import type { RollPoolThread, RollPoolReason } from '../../../types/roll'
import type { components } from '../../../generated/openapi'
import type { RollPoolStatus } from '../useRollCommittedPool'

type IssueCardsResponse = components['schemas']['IssueCardsResponse']
import { RollStage } from './RollStage'
import { RollStatusLine } from './RollStatusLine'
import {
  BookOpenIcon,
  ChevronRightIcon,
  CubeIcon,
  FunnelIcon,
  LockClosedIcon,
  XMarkIcon,
} from '@heroicons/react/24/outline'

/** Presentation-only state for the Night Shift Roll surfaces (#5981). */
export interface RollPresentationProps {
  /** The real die renderer, placed between the middle-row covers or above the gallery. */
  dieSlot: ReactNode
  /** Decorative carousel rotation while a committed roll is in flight. */
  isRolling?: boolean
}

interface ThreadPoolProps {
  pool: RollPoolThread[]
  dieSize?: number
  isRatingView: boolean
  selectedThreadId: number | null
  /**
   * Minimal empty-pool explanation from the same canonical eligibility inputs.
   * It never carries a list or whole-library report, only why the dice have no
   * faces.
   */
  emptyPoolReason?: RollPoolReason
  snoozedThreads: Array<{ id: number; title: string }>
  snoozedCovers?: Record<number, string | null>
  snoozedCount?: number
  snoozedExpanded: boolean
  onThreadClick: (thread: RollPoolThread) => void
  onUnsnooze: (threadId: number) => void
  onToggleSnoozed: () => void
  unsnoozeIsPending: boolean
  eligibleThreadIds?: number[] | null
  issueCards?: IssueCardsResponse | null
  browserSnoozedThreadIds?: number[] | null
  onResetDice?: () => void | Promise<boolean>
  resetDicePending?: boolean
  resetDiceError?: string
  /** Optional in isolated unit fixtures; the page always supplies it. */
  presentation?: RollPresentationProps
  /**
   * Whether `pool` is the committed pool (#6029). While the reads that follow
   * a committed die write are in flight or failed, the faces are withheld
   * rather than shown from a stale projection. Defaults to `ready`.
   */
  poolStatus?: RollPoolStatus
  /**
   * Last count a Roll read named while the pool is `updating` (#7626). The
   * status line keeps it instead of rendering a loading refetch as zero.
   */
  lastKnownPoolCount?: number | null
  /** Refresh-only recovery for an `unavailable` pool; never repeats a write. */
  onRetryPool?: () => void
  /** Named first blocker and recovery links for the `all_blocked` empty state (#6156). */
  blockedRecovery?: ReactNode
  /** Stable candidates trigger the page focuses after a direct read closes. */
  candidatesTriggerRef?: RefObject<HTMLButtonElement | null>
  /** Whether the Candidates drawer layer is open (#7713). */
  candidatesOpen?: boolean
  /** Open/close the Candidates drawer layer (#7713). */
  onOpenCandidates?: () => void
  onCloseCandidates?: () => void
  /** Largest die on the authoritative ladder, for the max-size notice. */
  maxDie?: number
  /** Clear action offered when the saved tag filters hide every face (#6512). */
  filteredOutAction?: ReactNode
  /**
   * Faces of the active die that carry a special action instead of a comic,
   * from the authoritative face plan (#6791). The die size and the comic
   * count are always reported separately; this only annotates the vacancy
   * note when actions occupy the remaining faces (#6793).
   */
  actionFaceCount?: number
  /**
   * Authenticated reader whose ambient pool fills the idle Roll wall (#6870).
   * Forwarded to the stage; the page supplies the session user id.
   */
  ownerId?: number
}

export function ThreadPool({
  pool,
  dieSize,
  isRatingView,
  selectedThreadId,
  emptyPoolReason,
  snoozedThreads,
  snoozedCovers,
  snoozedCount,
  snoozedExpanded,
  onThreadClick,
  onUnsnooze,
  onToggleSnoozed,
  unsnoozeIsPending,
  eligibleThreadIds,
  issueCards,
  browserSnoozedThreadIds,
  onResetDice,
  resetDicePending = false,
  resetDiceError = '',
  presentation,
  poolStatus = 'ready',
  lastKnownPoolCount = null,
  onRetryPool,
  blockedRecovery,
  candidatesTriggerRef,
  maxDie,
  filteredOutAction,
  actionFaceCount = 0,
  ownerId = 0,
  candidatesOpen,
  onOpenCandidates,
  onCloseCandidates,
}: ThreadPoolProps) {
  const navigate = useNavigate()
  const view: RollPresentationProps = presentation ?? { dieSlot: null, isRolling: false }
  const snoozedTotal = snoozedCount ?? snoozedThreads.length
  // The scoped eligible query applies the browser-owned snooze cookie that
  // bootstrap cannot see. Treat either source as snooze-backed emptiness so the
  // recovery CTA is reachable when a cookie alone removed every die face.
  const hasBrowserSnoozes = (browserSnoozedThreadIds?.length ?? 0) > 0
  const hasSnoozes = snoozedTotal > 0 || hasBrowserSnoozes
  // Same conditions the header used before #6940 moved them here: the offset
  // shows only when snoozes push the pool past the die, and the max-size note
  // only when snoozing can no longer grow it.
  const snoozeOffsetActive =
    snoozedThreads.length > 0 && dieSize != null && pool.length + snoozedThreads.length > dieSize
  const atMaxDie = snoozedThreads.length > 0 && dieSize != null && maxDie != null && dieSize >= maxDie
  const cardByIssueId = useMemo(
    () => new Map((issueCards?.items ?? []).map((card) => [card.issue_id, card])),
    [issueCards?.items],
  )
  // An explicitly empty scoped result means zero eligible faces, not a bootstrap fallback.
  const displayPool = eligibleThreadIds != null
    ? [...pool].sort((a, b) => {
        const rankA = eligibleThreadIds.indexOf(a.id)
        const rankB = eligibleThreadIds.indexOf(b.id)
        return (rankA === -1 ? Number.MAX_SAFE_INTEGER : rankA) - (rankB === -1 ? Number.MAX_SAFE_INTEGER : rankB)
      }).filter((thread) => eligibleThreadIds.includes(thread.id))
    : pool

  // A silent refresh renders the same board as a settled pool. With no faces
  // yet (a die step, for example) it keeps the die in place instead of showing
  // a status screen or claiming the queue is empty (#6107).
  // One fundamental design on every viewport: the real die fills the measured
  // stage and the candidate surface is an accessible picker, never a permanent
  // cover board or carousel (#6045).
  const board = (
    <RollStage
      pool={displayPool}
      cardByIssueId={cardByIssueId}
      dieSlot={view.dieSlot}
      selectedThreadId={selectedThreadId}
      isRolling={view.isRolling ?? false}
      isRatingView={isRatingView}
      ownerId={ownerId}
      onThreadClick={onThreadClick}
      candidatesTriggerRef={candidatesTriggerRef}
      candidatesOpen={candidatesOpen}
      onOpenCandidates={onOpenCandidates}
      onCloseCandidates={onCloseCandidates}
    />
  )

  return (
    <div
      className={`px-3 md:px-4 pb-[max(5rem,env(safe-area-inset-bottom))] md:pb-0 flex flex-col ${!isRatingView ? 'flex-1 min-h-0' : 'border-t border-[var(--theme-border)] pt-4 md:pt-8'}`}
    >
      {!isRatingView && (
        <RollStatusLine
          poolStatus={poolStatus}
          // While a refetch recomputes the window there are no committed faces
          // to count, but the last named count is still true-enough to show
          // with an "Updating…" marker. Never fall back to zero (#7626).
          inPlay={
            poolStatus === 'updating' && displayPool.length === 0
              ? lastKnownPoolCount
              : displayPool.length
          }
          dieSize={dieSize}
          snoozedOffset={snoozeOffsetActive ? snoozedThreads.length : 0}
          atMaxDie={atMaxDie}
          actionFaceCount={actionFaceCount}
        />
      )}

      {/* overflow-hidden keeps the stage (and its minimum-size die) inside this
          bounded pool region so it can never paint or hit-test over the
          snoozed disclosure below (#6931). overflow-clip (not overflow-hidden)
          also stops scrollIntoView from scrolling the pool itself. Keep it mounted through rating so
          the creator wall keeps its committed canvas across reroll (#7523). */}
      <div className={isRatingView ? 'hidden' : 'flex min-h-0 flex-1 flex-col space-y-2 overflow-clip'} data-roll-pool aria-busy={isRatingView ? undefined : poolStatus === 'updating'} aria-hidden={isRatingView || undefined} aria-label={isRatingView ? undefined : poolStatus === 'unavailable' ? 'Roll not current' : `${displayPool.length} in play, ${displayPool.length} matched result${displayPool.length === 1 ? '' : 's'}`}>
        {poolStatus === 'unavailable' ? (
          <div className="cover-wall-backing text-center py-6 space-y-3" data-testid="roll-pool-unavailable">
            <p className="text-xs font-bold text-[var(--theme-error)]" role="alert">
              The roll could not refresh. Your roll and snoozes are saved.
            </p>
            {onRetryPool ? (
              <button
                type="button"
                onClick={onRetryPool}
                className="h-11 min-h-[44px] px-4 hover:bg-[var(--theme-bg-hover)] border border-[var(--theme-comic-accent)]/20 rounded-xl text-xs font-semibold text-[var(--theme-comic-accent)] transition-colors"
              >
                Retry refresh
              </button>
            ) : null}
          </div>
        ) : poolStatus === 'updating' ? board : displayPool.length === 0 && emptyPoolReason === 'all_blocked' ? (
          <div className="cover-wall-backing text-center py-6 space-y-4">
            <LockClosedIcon className="mx-auto h-12 w-12 text-[var(--theme-text-muted)]" aria-hidden="true" />
            <div>
              <p className="text-sm font-bold text-[var(--theme-text-primary)]">
                Series are waiting on earlier issues
              </p>
              <p className="text-xs text-[var(--theme-text-muted)] mt-1">
                Your in-play series are blocked by an earlier issue. Check My Comics to see what needs to be read to unlock the dice.
              </p>
            </div>
            {blockedRecovery}
            <button
              onClick={() => navigate('/queue')}
              className="w-full h-11 min-h-[44px] hover:bg-[var(--theme-bg-hover)] border border-[var(--theme-comic-accent)]/20 rounded-xl text-xs font-semibold text-[var(--theme-comic-accent)] transition-colors"
            >
              Go to My Comics
            </button>
          </div>
        ) : displayPool.length === 0 && emptyPoolReason === 'all_completed' ? (
          <div className="cover-wall-backing text-center py-6 space-y-4">
            <BookOpenIcon className="mx-auto h-12 w-12 text-[var(--theme-text-muted)]" aria-hidden="true" />
            <div>
              <p className="text-sm font-bold text-[var(--theme-text-primary)]">
                Every series is completed
              </p>
              <p className="text-xs text-[var(--theme-text-muted)] mt-1">
                You&apos;ve read every issue in My Comics. Add a new series to keep rolling.
              </p>
            </div>
            <button
              onClick={() => navigate('/queue', { state: { openAddSeries: true } })}
              className="w-full h-11 min-h-[44px] hover:bg-[var(--theme-bg-hover)] border border-[var(--theme-comic-accent)]/20 rounded-xl text-xs font-semibold text-[var(--theme-comic-accent)] transition-colors"
            >
              + Add a Series
            </button>
          </div>
        ) : displayPool.length === 0 && emptyPoolReason === 'all_out_of_pool' ? (
          <div className="cover-wall-backing text-center py-6 space-y-4">
            <BookOpenIcon className="mx-auto h-12 w-12 text-[var(--theme-text-muted)]" aria-hidden="true" />
            <div>
              <p className="text-sm font-bold text-[var(--theme-text-primary)]">
                No series are in play
              </p>
              <p className="text-xs text-[var(--theme-text-muted)] mt-1">
                Your unread issues are not in My Comics or are excluded from this roll. Check My Comics to put them back in play.
              </p>
            </div>
            <button
              onClick={() => navigate('/queue')}
              className="w-full h-11 min-h-[44px] hover:bg-[var(--theme-bg-hover)] border border-[var(--theme-comic-accent)]/20 rounded-xl text-xs font-semibold text-[var(--theme-comic-accent)] transition-colors"
            >
              Go to My Comics
            </button>
          </div>
        ) : displayPool.length === 0 && emptyPoolReason === 'all_filtered_out' ? (
          <div className="cover-wall-backing text-center py-6 space-y-4">
            <FunnelIcon className="mx-auto h-12 w-12 text-[var(--theme-text-muted)]" aria-hidden="true" />
            <div>
              <p className="text-sm font-bold text-[var(--theme-text-primary)]">
                Every series is filtered out
              </p>
              <p className="text-xs text-[var(--theme-text-muted)] mt-1">
                Your Roll tag filters hide every in-play issue. Change or clear them to roll again.
              </p>
            </div>
            {filteredOutAction}
          </div>
        ) : displayPool.length === 0 && !hasSnoozes ? (
          <div className="cover-wall-backing text-center py-6 space-y-4">
            <CubeIcon className="mx-auto h-12 w-12 text-[var(--theme-text-muted)]" aria-hidden="true" />
            <div>
              <p className="text-sm font-bold text-[var(--theme-text-primary)]">Nothing to roll yet</p>
              <p className="text-xs text-[var(--theme-text-muted)] mt-1">My Comics is empty — add some comic series to get started.</p>
            </div>
            <button
              onClick={() => navigate('/queue', { state: { openAddSeries: true } })}
              className="w-full h-11 min-h-[44px] hover:bg-[var(--theme-bg-hover)] border border-[var(--theme-comic-accent)]/20 rounded-xl text-xs font-semibold text-[var(--theme-comic-accent)] transition-colors"
            >
              + Add a Series
            </button>
            <div className="text-left bg-[var(--theme-bg-panel)] rounded-xl p-4 mt-4">
              <p className="text-sm font-medium text-[var(--theme-text-muted)] mb-2">How it works:</p>
              <ul className="text-xs text-[var(--theme-text-muted)] space-y-1">
                <li>• Add the series you&apos;re reading</li>
                <li>• Roll the dice to pick what to read next</li>
                <li>• Set what to read first to keep series in reading order</li>
              </ul>
            </div>
          </div>
        ) : displayPool.length === 0 && hasSnoozes ? (
          // Only snooze-backed emptiness reaches here: authoritative blockers
          // (all_blocked / all_out_of_pool / all_completed) resolve in
          // the branches above and never promise that a reset clears them. A
          // browser-only snooze can still make the pool empty even when
          // bootstrap reports no snoozes, so it reconciles the cookie state
          // with the server reason here.
          <div className="cover-wall-backing text-center py-6 space-y-4">
            <LockClosedIcon className="mx-auto h-12 w-12 text-[var(--theme-text-muted)]" aria-hidden="true" />
            <div>
              <p className="text-sm font-bold text-[var(--theme-text-primary)]">
                Every series is snoozed
              </p>
              <p className="text-xs text-[var(--theme-text-muted)] mt-1">
                Add Comics or Reset Dice when resetting would bring comics back into this roll.
              </p>
            </div>
            <div className="flex flex-col gap-2">
              <button
                onClick={() => navigate('/queue', { state: { openAddSeries: true } })}
                className="w-full h-11 min-h-[44px] hover:bg-[var(--theme-bg-hover)] border border-[var(--theme-comic-accent)]/20 rounded-xl text-xs font-semibold text-[var(--theme-comic-accent)] transition-colors"
              >
                Add Comics
              </button>
              {onResetDice ? (
                <button
                  type="button"
                  onClick={() => {
                    void onResetDice()
                  }}
                  disabled={resetDicePending}
                  data-testid="reset-dice-zero-choice"
                  className="w-full h-11 min-h-[44px] hover:bg-[var(--theme-bg-hover)] border border-[var(--theme-comic-accent)]/20 rounded-xl text-xs font-semibold text-[var(--theme-comic-accent)] transition-colors disabled:opacity-50"
                >
                  {resetDicePending ? 'Resetting…' : 'Reset Dice'}
                </button>
              ) : null}
              {resetDiceError ? (
                <p className="text-xs font-bold text-[var(--theme-error)]" role="alert">
                  {resetDiceError}
                </p>
              ) : null}
              <button
                onClick={() => navigate('/queue')}
                className="w-full h-11 min-h-[44px] bg-transparent hover:bg-[var(--theme-bg-hover)] border border-[var(--theme-border)] rounded-xl text-xs font-semibold text-[var(--theme-text-primary)] transition-colors"
              >
                Go to My Comics
              </button>
            </div>
          </div>
        ) : board}
      </div>

      {!isRatingView && snoozedTotal === 0 && <div aria-hidden="true" className="roll-snooze-shelf" />}
      {snoozedThreads && snoozedTotal > 0 && !isRatingView && (
        /* The disclosure stays the topmost hit target even if
           stage content overflows toward it in a squeezed pool (#6931). */
        <div className="roll-snooze-shelf">
          <button
            type="button"
            onClick={onToggleSnoozed}
            aria-expanded={snoozedExpanded}
            className="h-full w-full px-4 py-2 bg-[var(--theme-bg-panel)]/5 border border-[var(--theme-border)]/10 rounded-xl flex items-center gap-2 hover:bg-[var(--theme-bg-hover)] transition-colors"
          >
            <ChevronRightIcon
              className={`h-4 w-4 shrink-0 text-[var(--theme-text-muted)] transition-transform ${snoozedExpanded ? 'rotate-90' : ''}`}
              aria-hidden="true"
            />
            <span className="text-[10px] font-black text-[var(--theme-text-muted)] uppercase tracking-widest cursor-help border-b border-dashed border-[var(--theme-border)]">
              Snoozed ({snoozedTotal})
            </span>
          </button>
          {snoozedExpanded && (
            <div className="roll-snooze-list space-y-1">
              {snoozedThreads.map((thread) => (
                <div
                  key={thread.id}
                  className="flex items-center gap-2 px-4 py-2 bg-[var(--theme-bg-panel)] border border-[var(--theme-border)] rounded-lg"
                >
                  <ComicIssueCover
                    displaySize={ROLL_COVER_SIZE}
                    coverImageUrl={snoozedCovers?.[thread.id] ?? null}
                    threadTitle={thread.title}
                    issueNumber=""
                    variant="compact"
                    imageClassName="h-full w-full object-cover"
                  />
                  <p className="flex-1 text-sm text-[var(--theme-text-muted)] truncate">{thread.title}</p>
                  <button
                    type="button"
                    onClick={() => onUnsnooze(thread.id)}
                    disabled={unsnoozeIsPending}
                    className="inline-flex min-h-7 min-w-7 items-center justify-center px-2 text-xs text-[var(--theme-error)] hover:text-[var(--theme-error)] hover:bg-[var(--theme-error)]/10 rounded-lg transition-colors disabled:opacity-50 focus:ring-2 focus:ring-[var(--theme-focus-ring)]"
                    title="Unsnooze this comic"
                    aria-label="Unsnooze this comic"
                  >
                    <XMarkIcon className="h-4 w-4" aria-hidden="true" />
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>
      )}


    </div>
  )
}
