import { useCallback, useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode, type RefObject } from 'react'
import Modal from '../../../components/Modal'
import { ComicIssueCover } from '../../../components/ComicIssueCard'
import { ROLL_COVER_SIZE } from '../../../utils/coverImageSource'
import { AmbientCoverGallery } from '../../../components/AmbientCoverGallery'
import type { IssueCard } from '../../../services/issueCardsApi'
import type { RollPoolThread } from '../../../types/roll'
import { useHeldWall } from '../../../contexts/AmbientWallContext'
import { computeHeroDieSize, hasAmbientWallSpace } from '../rollStageLayout'

interface RollStageProps {
  /** Authoritative ordered pool; never reordered here. */
  pool: RollPoolThread[]
  cardByIssueId: Map<number, IssueCard>
  /** The single real die renderer, owned by the page. */
  dieSlot: ReactNode
  selectedThreadId: number | null
  isRolling: boolean
  onThreadClick: (thread: RollPoolThread) => void
  /** Stable control the page restores focus to after a direct read closes. */
  candidatesTriggerRef?: RefObject<HTMLButtonElement | null>
  /** Rating composition owns the workspace; the creator showcase stays suspended. */
  isRatingView?: boolean
  /**
   * Authenticated reader whose creators the showcase walks (#6870). The page
   * supplies it from the session user.
   */
  ownerId?: number
  /**
   * Controlled Candidates drawer state. When supplied the page owns the drawer
   * and coordinates it with the sheet and reader layers (#7713); otherwise
   * RollStage manages the drawer itself (standalone use in tests).
   */
  candidatesOpen?: boolean
  onOpenCandidates?: () => void
  onCloseCandidates?: () => void
}

function candidateLabel(thread: RollPoolThread, face: number, card: IssueCard | undefined): string {
  const title = card?.thread_title ?? thread.title
  const issueNumber = card?.issue_number ?? thread.issue_number
  const tagNames = (thread.tags ?? []).map((tag) => tag.name).filter(Boolean)
  const routeLabels = (thread.route_labels ?? []).filter(Boolean)
  return `Die face ${face}: ${title}${issueNumber ? `, issue ${issueNumber}` : ''}${
    tagNames.length ? `, tagged ${tagNames.join(', ')}` : ''
  }${routeLabels.length ? `, connected to ${routeLabels.join(', ')}` : ''}${
    (thread.overflow_routes_count ?? 0) > 0
      ? `, ${thread.overflow_routes_count} more connected routes`
      : ''
  }. Open issue actions.`
}

/**
 * The single Roll centerpiece (issue #6045). The cover board and wraparound
 * carousel are gone: one comic-faced solid is sized from the measured stage,
 * and the eligible faces stay reachable through a compact candidate picker
 * that opens the existing shared issue-action surface. Nothing here rolls,
 * reorders or mutates the pool — the die button remains the only Roll action.
 */
export function RollStage({
  pool,
  cardByIssueId,
  dieSlot,
  selectedThreadId,
  isRolling,
  isRatingView = false,
  ownerId = 0,
  onThreadClick,
  candidatesTriggerRef,
  candidatesOpen: controlledCandidatesOpen,
  onOpenCandidates,
  onCloseCandidates,
}: RollStageProps) {
  const stageRef = useRef<HTMLDivElement>(null)
  const [size, setSize] = useState(0)
  const [stageBox, setStageBox] = useState({ width: 0, height: 0 })
  // Standalone drawer state, used when the page does not control the drawer.
  const [internalCandidatesOpen, setInternalCandidatesOpen] = useState(false)
  const candidatesOpen =
    controlledCandidatesOpen ?? internalCandidatesOpen

  const measure = useCallback(() => {
    // The rating workspace hides the pool with display: none. A zero
    // measurement there is not a real stage resize: publishing it would
    // unmount the committed wall while the stage itself stays mounted.
    const node = stageRef.current
    if (node == null || isRatingView) return
    // A hidden stage reports 0x0. A stale ResizeObserver callback can run
    // while the rating workspace hides the stage; ignore that zero so the
    // measured stage and its committed wall survive to the next reveal.
    if (node.clientWidth === 0 && node.clientHeight === 0) return
    const stageWidth = node.clientWidth
    const stageHeight = node.clientHeight
    setStageBox({ width: stageWidth, height: stageHeight })
    // The creator credit and its controls occupy a reserved band inside the
    // stage on phones (#8014). Size the die from the remaining content box so
    // it stays square and clear of that band.
    const style = getComputedStyle(node)
    const paddingX = (Number.parseFloat(style.paddingLeft) || 0) + (Number.parseFloat(style.paddingRight) || 0)
    const paddingY = (Number.parseFloat(style.paddingTop) || 0) + (Number.parseFloat(style.paddingBottom) || 0)
    setSize(computeHeroDieSize(stageWidth - paddingX, stageHeight - paddingY))
  }, [isRatingView])

  useEffect(() => {
    measure()
    const node = stageRef.current
    if (node == null || typeof ResizeObserver === 'undefined') return
    const observer = new ResizeObserver(measure)
    observer.observe(node)
    return () => observer.disconnect()
  }, [measure])

  // The stage can settle before the observer reports a size (or never report
  // one in jsdom); measuring on every pool change keeps a real die visible.
  // #7247: measure in a layout effect when the visible pool changes,
  // including when reroll reveals the stage again, before the next paint.
  useLayoutEffect(() => {
    measure()
  }, [pool.length, measure])

  // The creator showcase supplies the shell wall's artwork and the credit and
  // control shown here (#8014). It mounts once the measured stage has room for
  // them beside the die (#6870). A roll or the rating workspace suspends its
  // rotation without taking its art off the wall (#6936); only the credit and
  // control leave with the rating workspace.
  useHeldWall(isRolling)
  const showcaseEligible = hasAmbientWallSpace(stageBox.width, stageBox.height)
  const showcaseSuspended = isRolling || isRatingView
  const showcaseShown = showcaseEligible && !isRatingView

  // SAFETY: `--roll-hero-size` is a custom CSS property accepted by React's
  // CSSProperties index signature; the value is a bounded pixel string.
  // Until the first layout measurement the stylesheet default (320px) stays
  // in force, so a remount never paints the die at 0px.
  const stageStyle = size > 0 ? ({
    '--roll-hero-size': `${size}px`,
  } as CSSProperties) : undefined

  return (
    <div className="roll-stage" data-testid="roll-stage" ref={stageRef} style={stageStyle}>
      {showcaseEligible && (
        <AmbientCoverGallery
          variant="wall"
          ownerId={ownerId}
          suspended={showcaseSuspended}
          className={showcaseShown ? '' : 'hidden'}
        />
      )}
      <div className="roll-die-hero">{dieSlot}</div>
      <div className="roll-stage-meta">
        <button
          type="button"
          ref={candidatesTriggerRef}
          data-testid="roll-candidates-trigger"
          aria-label={`Comics in this roll (${pool.length})`}
          aria-haspopup="dialog"
          onClick={() => {
            if (controlledCandidatesOpen === undefined) setInternalCandidatesOpen(true)
            onOpenCandidates?.()
          }}
          disabled={isRolling || pool.length === 0}
          className="cover-wall-backing min-h-11 px-3 text-sm font-medium text-[var(--theme-text-muted)] underline underline-offset-4 transition-colors hover:text-[var(--theme-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] disabled:opacity-50"
        >
          Comics in this roll<span aria-hidden="true" className="sr-only">{` (${pool.length})`}</span>
        </button>
      </div>
      <Modal
        isOpen={candidatesOpen}
        title="Comics in this roll"
        data-testid="roll-candidates-dialog"
        onClose={() => {
          if (controlledCandidatesOpen === undefined) setInternalCandidatesOpen(false)
          onCloseCandidates?.()
        }}
        size="large"
      >
        <p className="mb-3 text-xs text-[var(--theme-text-muted)]">
          Inspect a comic and its exact issue actions. Browsing never rolls the die.
        </p>
        <ul className="space-y-2" aria-label="Comics in this roll">
          {pool.map((thread, index) => {
            const face = index + 1
            const card = thread.issue_id != null ? cardByIssueId.get(thread.issue_id) : undefined
            return (
              <li key={thread.id}>
                <button
                  type="button"
                  data-roll-face={face}
                  data-roll-thread-id={thread.id}
                  aria-label={candidateLabel(thread, face, card)}
                  aria-haspopup="dialog"
                  aria-pressed={selectedThreadId != null && Number(selectedThreadId) === thread.id}
                  onClick={() => {
                    // Keep the drawer open: the sheet stacks on top of it (#7713).
                    onThreadClick(thread)
                  }}
                  className="flex w-full min-h-11 items-center gap-3 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 py-2 text-left transition-colors hover:border-[var(--theme-comic-accent)]/40 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
                >
                  <ComicIssueCover
                    displaySize={ROLL_COVER_SIZE}
                    coverImageUrl={card?.cover_image_url ?? null}
                    threadTitle={card?.thread_title ?? thread.title}
                    issueNumber={`${card?.issue_number ?? thread.issue_number ?? ''}`}
                    variant="compact"
                    imageClassName="h-full w-full object-cover"
                  />
                  <span className="grid h-8 w-8 shrink-0 place-items-center rounded-lg bg-[var(--theme-primary-action)]/15 text-xs font-black text-[var(--theme-comic-accent)]" aria-hidden="true">
                    {face}
                  </span>
                  <span className="min-w-0 flex-1 truncate text-sm font-bold text-[var(--theme-text-primary)]">
                    {card?.thread_title ?? thread.title}
                  </span>
                  {card?.issue_number ?? thread.issue_number ? (
                    <span className="shrink-0 text-xs text-[var(--theme-text-muted)]">
                      #{card?.issue_number ?? thread.issue_number}
                    </span>
                  ) : null}
                </button>
              </li>
            )
          })}
        </ul>
      </Modal>
    </div>
  )
}
