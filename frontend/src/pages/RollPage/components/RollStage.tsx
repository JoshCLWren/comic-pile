import { useCallback, useEffect, useRef, useState, type CSSProperties, type ReactNode } from 'react'
import Modal from '../../../components/Modal'
import { ComicIssueCover } from '../../../components/ComicIssueCard'
import type { IssueCard } from '../../../services/issueCardsApi'
import type { RollBootstrapThread } from '../../../types/rollBootstrap'
import { computeHeroDieSize } from '../rollStageLayout'

interface RollStageProps {
  /** Authoritative ordered pool; never reordered here. */
  pool: RollBootstrapThread[]
  cardByIssueId: Map<number, IssueCard>
  /** The single real die renderer, owned by the page. */
  dieSlot: ReactNode
  selectedThreadId: number | null
  isRolling: boolean
  onThreadClick: (thread: RollBootstrapThread) => void
}

function candidateLabel(thread: RollBootstrapThread, face: number, card: IssueCard | undefined): string {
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
  onThreadClick,
}: RollStageProps) {
  const stageRef = useRef<HTMLDivElement>(null)
  const [size, setSize] = useState(0)
  const [candidatesOpen, setCandidatesOpen] = useState(false)

  // Write the measured size straight to the stage before React's next commit,
  // so a live resize/orientation change never paints one frame with the old
  // die size and a transient page overflow (#6045 acceptance).
  const applyMeasuredSize = useCallback(() => {
    const node = stageRef.current
    if (node == null) return
    const next = computeHeroDieSize(node.clientWidth, node.clientHeight)
    node.style.setProperty('--roll-hero-size', `${next}px`)
    setSize(next)
  }, [])

  useEffect(() => {
    const node = stageRef.current
    if (node == null || typeof ResizeObserver === 'undefined') return
    applyMeasuredSize()
    const observer = new ResizeObserver(applyMeasuredSize)
    observer.observe(node)
    return () => observer.disconnect()
  }, [applyMeasuredSize])

  // The stage can settle before the observer reports a size (or never report
  // one in jsdom); measuring on every pool change keeps a real die visible.
  useEffect(() => {
    applyMeasuredSize()
  }, [applyMeasuredSize, pool.length])

  // SAFETY: `--roll-hero-size` is a custom CSS property accepted by React's
  // CSSProperties index signature; the value is a bounded pixel string.
  const stageStyle = { '--roll-hero-size': `${size}px` } as CSSProperties

  return (
    <div className="roll-stage" data-testid="roll-stage" ref={stageRef} style={stageStyle}>
      <div className="roll-die-hero">{dieSlot}</div>
      <div className="roll-stage-meta">
        <button
          type="button"
          data-testid="roll-candidates-trigger"
          aria-haspopup="dialog"
          onClick={() => setCandidatesOpen(true)}
          disabled={isRolling || pool.length === 0}
          className="min-h-11 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 text-[10px] font-black uppercase tracking-widest text-[var(--theme-text-primary)] transition-colors hover:border-[var(--theme-comic-accent)]/40 hover:text-[var(--theme-comic-accent)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] disabled:opacity-50"
        >
          Candidates ({pool.length})
        </button>
      </div>
      <Modal
        isOpen={candidatesOpen}
        title="Roll candidates"
        data-testid="roll-candidates-dialog"
        onClose={() => setCandidatesOpen(false)}
        size="large"
      >
        <p className="mb-3 text-xs text-[var(--theme-text-muted)]">
          Inspect a comic and its exact issue actions. Browsing never rolls the die.
        </p>
        <ul className="space-y-2" aria-label="Eligible candidates">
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
                    setCandidatesOpen(false)
                    onThreadClick(thread)
                  }}
                  className="flex w-full min-h-11 items-center gap-3 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 py-2 text-left transition-colors hover:border-[var(--theme-comic-accent)]/40 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
                >
                  <ComicIssueCover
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
