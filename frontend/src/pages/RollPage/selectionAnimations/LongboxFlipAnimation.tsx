import { useEffect, useMemo, useRef } from 'react'

export interface LongboxCandidate {
  threadId: number
  issueId: number | null
  title: string
  issueNumber: string | null
  coverUrl: string | null
}

interface LongboxFlipAnimationProps {
  candidates: readonly LongboxCandidate[]
  winnerThreadId: number
  winnerIssueId: number | null
  isRolling: boolean
  resultLabel: string
}

function isWinner(candidate: LongboxCandidate, winnerThreadId: number, winnerIssueId: number | null): boolean {
  if (winnerIssueId != null && candidate.issueId != null) return candidate.issueId === winnerIssueId
  return candidate.threadId === winnerThreadId
}

export function LongboxFlipAnimation({
  candidates,
  winnerThreadId,
  winnerIssueId,
  isRolling,
  resultLabel,
}: LongboxFlipAnimationProps) {
  const ref = useRef<HTMLDivElement>(null)

  useEffect(() => {
    ref.current?.focus({ preventScroll: true })
  }, [])

  const winner = useMemo(
    () => candidates.find((candidate) => isWinner(candidate, winnerThreadId, winnerIssueId)) ?? null,
    [candidates, winnerIssueId, winnerThreadId],
  )

  // Decorative riffle cards: stable order, exclude the winner, cap to keep the
  // bin readable on a phone. The winner is rendered separately as the pulled card.
  const riffleCards = useMemo(() => {
    const others = candidates.filter((candidate) => !isWinner(candidate, winnerThreadId, winnerIssueId))
    return others.slice(0, 6)
  }, [candidates, winnerIssueId, winnerThreadId])

  const winnerTitle = winner?.title ?? resultLabel
  const winnerIssue = winner?.issueNumber ?? null

  return (
    <div
      ref={ref}
      className="roll-longbox-animation"
      data-testid="roll-longbox-animation"
      data-selection-animation="longbox"
      data-rolling={isRolling ? 'true' : 'false'}
      role="status"
      aria-live="polite"
      aria-atomic="true"
      aria-busy={isRolling}
      aria-label="Longbox flip selection animation"
      tabIndex={-1}
    >
      <div className="roll-longbox-label">Longbox flip</div>
      <div className="roll-longbox-bin" aria-hidden="true">
        <div className="roll-longbox-stack">
          {riffleCards.map((card, index) => {
            // SAFETY: --riffle-index is a numeric CSS custom property consumed by
            // roll-stage.css; the browser applies it unchanged as a layout offset.
            const riffleStyle = { ['--riffle-index' as string]: index }
            return (
              <div
                key={`${card.threadId}-${card.issueId ?? 'none'}-${index}`}
                className="roll-longbox-riffle-card"
                style={riffleStyle}
              >
                {card.coverUrl ? (
                  <img src={card.coverUrl} alt="" className="roll-longbox-card-image" loading="eager" />
                ) : (
                  <div className="roll-longbox-card-fallback">
                    <span className="roll-longbox-card-fallback-title">{card.title}</span>
                  </div>
                )}
              </div>
            )
          })}
          <div className="roll-longbox-winner-card" data-testid="roll-longbox-winner">
            {winner?.coverUrl ? (
              <img src={winner.coverUrl} alt="" className="roll-longbox-card-image" loading="eager" />
            ) : (
              <div className="roll-longbox-card-fallback roll-longbox-card-fallback-winner">
                <span className="roll-longbox-card-fallback-title">{winnerTitle}</span>
                {winnerIssue ? <span className="roll-longbox-card-fallback-issue">#{winnerIssue}</span> : null}
              </div>
            )}
          </div>
        </div>
      </div>
      <div className="roll-longbox-result" data-testid="roll-longbox-result">
        <p className="roll-longbox-result-eyebrow">{isRolling ? 'Revealing your pick…' : 'Your pick'}</p>
        <p className="roll-longbox-result-title">{winnerTitle}</p>
        {winnerIssue ? <p className="roll-longbox-result-issue">Issue #{winnerIssue}</p> : null}
      </div>
    </div>
  )
}
