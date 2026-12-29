import { useEffect, useRef, useState } from 'react'
import { ComicIssueCover } from '../../../components/ComicIssueCard'
import type { IssueCard } from '../../../services/issueCardsApi'
import type { RollPoolThread } from '../../../types/roll'
import type { RollResponse } from '../../../types/roll'

interface DeckSelectionAnimationProps {
  pool: RollPoolThread[]
  cardByIssueId: Map<number, IssueCard>
  winner: RollResponse
  isRolling: boolean
  reducedMotion: boolean
}

function winnerLabel(winner: RollResponse): string {
  const issue = winner.issue_number ? ` #${winner.issue_number}` : ''
  return `${winner.title}${issue}`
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
  cardByIssueId,
  winner,
  isRolling,
  reducedMotion,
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

  const winnerCard = winner.issue_id != null ? cardByIssueId.get(winner.issue_id) : undefined
  const winnerTitle = winnerCard?.thread_title ?? winner.title
  const winnerIssueNumber = winnerCard?.issue_number ?? winner.issue_number ?? ''
  const coverUrl = winnerCard?.cover_image_url ?? null
  // A few decorative backs give the shuffle a readable "deck" shape.
  const backCount = Math.min(3, Math.max(1, pool.length > 1 ? 3 : 1))

  return (
    <div
      ref={ref}
      className="roll-deck-animation"
      data-testid="selection-deck-animation"
      data-selection-animation="deck"
      data-rolling={isRolling ? 'true' : 'false'}
      data-drawn={drawn ? 'true' : 'false'}
      data-winner-thread-id={winner.thread_id}
      data-winner-issue-id={winner.issue_id ?? ''}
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
        {drawn ? `Selected: ${winnerLabel(winner)}` : 'Shuffling the deck…'}
      </p>
    </div>
  )
}
