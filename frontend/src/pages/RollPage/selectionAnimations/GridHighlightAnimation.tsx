import { useEffect, useMemo, useRef, useState } from 'react'
import type { RollPoolThread } from '../../../types/roll'
import type { IssueCard } from '../../../services/issueCardsApi'

export interface GridHighlightCandidate {
  threadId: number
  title: string
  issueNumber: string | null
  coverImageUrl: string | null
}

export function gridCandidatesFromPool(
  pool: readonly RollPoolThread[],
  cardByIssueId: ReadonlyMap<number, IssueCard>,
): GridHighlightCandidate[] {
  return pool.map((thread) => {
    const card = thread.issue_id != null ? cardByIssueId.get(thread.issue_id) : undefined
    return {
      threadId: thread.id,
      title: card?.thread_title ?? thread.title,
      issueNumber: `${card?.issue_number ?? thread.issue_number ?? ''}` || null,
      coverImageUrl: card?.cover_image_url ?? null,
    }
  })
}

function buildHighlightPath(cellCount: number, winnerIndex: number): number[] {
  if (cellCount <= 0) return []
  if (cellCount === 1) return [0]
  const safeWinner = ((winnerIndex % cellCount) + cellCount) % cellCount
  // Deterministic travel: sweep across the grid, slow into the winner.
  const path: number[] = []
  const totalSteps = Math.min(12, Math.max(8, cellCount + 4))
  let cursor = 0
  for (let step = 0; step < totalSteps; step += 1) {
    path.push(cursor % cellCount)
    cursor += 1
  }
  // Ensure the final hops decelerate into the winner.
  const tail: number[] = []
  let back = (safeWinner - 3 + cellCount) % cellCount
  for (let i = 0; i < 3; i += 1) {
    tail.push((back + i) % cellCount)
  }
  tail.push(safeWinner)
  // Replace end of path with a unique-ish decelerating tail ending at winner.
  const base = path.slice(0, Math.max(0, path.length - tail.length))
  const merged = [...base, ...tail]
  // Guarantee final element is winner.
  if (merged[merged.length - 1] !== safeWinner) merged.push(safeWinner)
  return merged
}

function stepDelayMs(stepIndex: number, totalSteps: number, reducedMotion: boolean): number {
  if (reducedMotion) return 0
  // Ease-out: starts quick, slows near the end. Total ~1000-1400ms.
  const progress = totalSteps <= 1 ? 1 : stepIndex / (totalSteps - 1)
  return Math.round(55 + progress * progress * 120)
}

interface GridHighlightAnimationProps {
  candidates: readonly GridHighlightCandidate[]
  winnerThreadId: number | null
  reducedMotion: boolean
  isRolling: boolean
  resultLabel?: string | null
}

export function GridHighlightAnimation({
  candidates,
  winnerThreadId,
  reducedMotion,
  isRolling,
  resultLabel,
}: GridHighlightAnimationProps) {
  const winnerIndex = useMemo(() => {
    if (winnerThreadId == null) return 0
    const index = candidates.findIndex((candidate) => candidate.threadId === winnerThreadId)
    return index >= 0 ? index : 0
  }, [candidates, winnerThreadId])

  const path = useMemo(
    () => buildHighlightPath(candidates.length, winnerIndex),
    [candidates.length, winnerIndex],
  )

  const [highlightIndex, setHighlightIndex] = useState<number>(reducedMotion ? winnerIndex : (path[0] ?? winnerIndex))
  const [settled, setSettled] = useState<boolean>(reducedMotion || candidates.length <= 1)
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  const liveRef = useRef<HTMLDivElement>(null)

  useEffect(() => {
    if (reducedMotion) {
      setHighlightIndex(winnerIndex)
      setSettled(true)
      return
    }
    if (candidates.length <= 1) {
      setHighlightIndex(winnerIndex)
      setSettled(true)
      return
    }

    let step = 0
    setHighlightIndex(path[0] ?? winnerIndex)
    setSettled(false)

    const schedule = () => {
      const nextStep = step + 1
      if (nextStep >= path.length) {
        setHighlightIndex(winnerIndex)
        setSettled(true)
        return
      }
      const delay = stepDelayMs(step, path.length, reducedMotion)
      timerRef.current = setTimeout(() => {
        step = nextStep
        setHighlightIndex(path[step] ?? winnerIndex)
        if (step >= path.length - 1) {
          setSettled(true)
          return
        }
        schedule()
      }, delay)
    }

    schedule()
    return () => {
      if (timerRef.current) {
        clearTimeout(timerRef.current)
        timerRef.current = null
      }
    }
  }, [candidates.length, path, reducedMotion, winnerIndex])

  useEffect(() => {
    if (settled) {
      liveRef.current?.focus?.({ preventScroll: true })
    }
  }, [settled])

  const winner = candidates[winnerIndex]
  const statusText = !isRolling
    ? (resultLabel ?? (winner ? `Selected: ${winner.title}${winner.issueNumber ? ` #${winner.issueNumber}` : ''}` : 'Selected'))
    : (settled && winner
      ? `Selected: ${winner.title}${winner.issueNumber ? ` #${winner.issueNumber}` : ''}`
      : 'Revealing your pick…')

  return (
    <div
      className="roll-selection-animation-grid"
      data-testid="selection-animation-grid"
      data-selection-animation="grid"
      data-rolling={isRolling ? 'true' : 'false'}
      data-settled={settled ? 'true' : 'false'}
      aria-label="Grid highlight selection animation"
    >
      <div className="roll-selection-animation-grid-header">
        <div className="roll-selection-animation-placeholder-label">Grid highlight</div>
        <div className="roll-selection-animation-placeholder-status" aria-hidden="true">
          {statusText}
        </div>
      </div>
      <div
        className="roll-selection-animation-grid-cells"
        role="list"
        aria-label="Comics in this roll"
        aria-hidden={isRolling && !settled ? 'true' : undefined}
      >
        {candidates.map((candidate, index) => {
          const isHighlighted = index === highlightIndex
          const isWinner = index === winnerIndex
          const showAsSelected = settled && isWinner
          return (
            <div
              key={candidate.threadId}
              role="listitem"
              className={[
                'roll-selection-animation-grid-cell',
                isHighlighted ? 'is-highlighted' : '',
                showAsSelected ? 'is-selected' : '',
              ].filter(Boolean).join(' ')}
              data-thread-id={candidate.threadId}
              data-highlighted={isHighlighted ? 'true' : 'false'}
              data-selected={showAsSelected ? 'true' : 'false'}
              aria-current={showAsSelected ? 'true' : undefined}
              aria-label={`${candidate.title}${candidate.issueNumber ? ` issue ${candidate.issueNumber}` : ''}${showAsSelected ? ', selected' : ''}`}
            >
              <div className="roll-selection-animation-grid-cover" aria-hidden="true">
                {candidate.coverImageUrl ? (
                  <img
                    src={candidate.coverImageUrl}
                    alt=""
                    loading="eager"
                    decoding="async"
                    className="roll-selection-animation-grid-cover-image"
                  />
                ) : (
                  <div className="roll-selection-animation-grid-cover-fallback">
                    <span>{candidate.title.slice(0, 1).toUpperCase()}</span>
                  </div>
                )}
              </div>
              <div className="roll-selection-animation-grid-meta">
                <span className="roll-selection-animation-grid-face" aria-hidden="true">{index + 1}</span>
                <span className="roll-selection-animation-grid-title">{candidate.title}</span>
              </div>
              {showAsSelected && (
                <span className="roll-selection-animation-grid-badge">Selected</span>
              )}
            </div>
          )
        })}
      </div>
      <div
        ref={liveRef}
        className="sr-only"
        role="status"
        aria-live="polite"
        aria-atomic="true"
        data-testid="selection-animation-grid-status"
      >
        {statusText}
      </div>
    </div>
  )
}
