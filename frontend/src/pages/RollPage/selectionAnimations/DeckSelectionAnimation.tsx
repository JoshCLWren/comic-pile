import { useEffect, useRef, useState } from 'react'
import { ComicIssueCover } from '../../../components/ComicIssueCard'
import { ROLL_COVER_SIZE } from '../../../utils/coverImageSource'

interface PoolThread {
  id: number
  issue_id?: number | null
}

interface CardItem {
  issue_id?: number | null
  thread_title?: string | null
  issue_number?: string | null
  cover_image_url?: string | null
}

interface Winner {
  threadId: number
  issueId: number | null
  title: string
  issueNumber: string | null
}

interface DeckSelectionAnimationProps {
  pool: PoolThread[]
  cardItems: CardItem[]
  winner: Winner
  isRolling: boolean
  reducedMotion?: boolean
}

function winnerLabel(title: string, issueNumber: string): string {
  return issueNumber ? `${title} #${issueNumber}` : title
}

/**
 * Shuffled-deck selection animation (issue #8123).
 *
 * The winner is pre-decided by the server before playback. The shuffle is
 * decorative; only the pre-decided winner is ever revealed face up. Reduced
 * motion collapses to a static face-up winner card with no travel/shuffle.
 */
export function DeckSelectionAnimation({
  pool,
  cardItems,
  winner,
  isRolling,
  reducedMotion = false,
}: DeckSelectionAnimationProps) {
  const ref = useRef<HTMLDivElement>(null)
  const [drawn, setDrawn] = useState(reducedMotion)

  useEffect(() => {
    ref.current?.focus({ preventScroll: true })
  }, [])

  useEffect(() => {
    if (reducedMotion) {
      setDrawn(true)
      return
    }
    // Draw the pre-decided winner after a short decorative shuffle.
    const timer = setTimeout(() => setDrawn(true), 650)
    return () => clearTimeout(timer)
  }, [reducedMotion])

  const card = winner.issueId != null ? cardItems.find((c) => c.issue_id === winner.issueId) : undefined
  const winnerTitle = card?.thread_title ?? winner.title
  const winnerIssueNumber = card?.issue_number ?? winner.issueNumber ?? ''
  const coverUrl = card?.cover_image_url ?? null
  // A few decorative backs give the shuffle a readable "deck" shape.
  const backCount = Math.min(3, Math.max(1, pool.length > 1 ? 3 : 1))
  const resolvedWinnerLabel = winnerLabel(winnerTitle, winnerIssueNumber)

  return (
    <div
      ref={ref}
      className="roll-deck-animation"
      data-testid="selection-deck-animation"
      data-selection-animation="deck"
      data-rolling={isRolling ? 'true' : 'false'}
      data-drawn={drawn ? 'true' : 'false'}
      data-winner-thread-id={winner.threadId}
      data-winner-issue-id={winner.issueId ?? ''}
      role="status"
      aria-live="polite"
      aria-atomic="true"
      aria-busy={isRolling && !drawn}
      aria-label="Shuffled deck selection animation"
      tabIndex={-1}
    >
      <div className="roll-deck-stage" aria-hidden="true">
        {Array.from({ length: backCount }, (_, index) => (
          <div
            key={index}
            className={`roll-deck-card roll-deck-card-back roll-deck-card-back-${index + 1}`}
            data-testid="selection-deck-back"
          >
            <span className="roll-deck-card-back-mark">CP</span>
          </div>
        ))}
      </div>

      <div
        className={`roll-deck-drawn ${drawn ? 'roll-deck-drawn-revealed' : 'roll-deck-drawn-hidden'}`}
        data-testid="selection-deck-drawn-card"
      >
        <div className="roll-deck-drawn-cover">
          <ComicIssueCover
            displaySize={ROLL_COVER_SIZE}
            coverImageUrl={coverUrl}
            threadTitle={winnerTitle}
            issueNumber={`${winnerIssueNumber}`}
            variant="compact"
            imageClassName="h-full w-full object-cover"
          />
        </div>
        <div className="roll-deck-drawn-meta">
          <p className="roll-deck-drawn-eyebrow">Your pick</p>
          <p className="roll-deck-drawn-title" data-testid="selection-deck-drawn-title">
            {winnerTitle}
          </p>
          {winnerIssueNumber ? (
            <p className="roll-deck-drawn-issue" data-testid="selection-deck-drawn-issue">
              #{winnerIssueNumber}
            </p>
          ) : null}
        </div>
      </div>

      <p className="roll-deck-status">
        {drawn ? `Selected: ${resolvedWinnerLabel}` : 'Shuffling the deck…'}
      </p>
    </div>
  )
}
