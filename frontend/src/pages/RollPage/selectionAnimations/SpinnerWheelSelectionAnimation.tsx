import { useEffect, useMemo, useRef, useState } from 'react'
import type { IssueCard } from '../../../services/issueCardsApi'
import type { RollPoolThread } from '../../../types/roll'

interface SpinnerWheelSelectionAnimationProps {
  pool: RollPoolThread[]
  cardsByIssueId: Map<number, IssueCard>
  winnerThreadId: number | null
  isRolling: boolean
  reducedMotion: boolean
}

function segmentLabel(thread: RollPoolThread, card: IssueCard | undefined): string {
  const issue = card?.issue_number ?? thread.issue_number
  if (issue) return `#${issue}`
  const title = (card?.thread_title ?? thread.title).trim()
  return title.length > 8 ? `${title.slice(0, 7)}…` : title || '•'
}

function winnerLabel(thread: RollPoolThread | undefined, card: IssueCard | undefined): string {
  if (!thread) return 'your pick'
  const title = card?.thread_title ?? thread.title
  const issue = card?.issue_number ?? thread.issue_number
  return issue ? `${title} #${issue}` : title
}

function polarToCartesian(cx: number, cy: number, radius: number, angleDeg: number) {
  const angle = ((angleDeg - 90) * Math.PI) / 180
  return { x: cx + radius * Math.cos(angle), y: cy + radius * Math.sin(angle) }
}

function describeSlice(cx: number, cy: number, radius: number, startAngle: number, endAngle: number): string {
  // A full circle can't be represented by one SVG arc (start == end). Use two
  // half-arcs so a single-candidate pool still renders a visible segment.
  if (endAngle - startAngle >= 359.999) {
    const mid = startAngle + 180
    const a = polarToCartesian(cx, cy, radius, startAngle)
    const b = polarToCartesian(cx, cy, radius, mid)
    return `M ${cx} ${cy} L ${a.x} ${a.y} A ${radius} ${radius} 0 1 0 ${b.x} ${b.y} A ${radius} ${radius} 0 1 0 ${a.x} ${a.y} Z`
  }
  const start = polarToCartesian(cx, cy, radius, endAngle)
  const end = polarToCartesian(cx, cy, radius, startAngle)
  const largeArc = endAngle - startAngle > 180 ? 1 : 0
  return `M ${cx} ${cy} L ${start.x} ${start.y} A ${radius} ${radius} 0 ${largeArc} 0 ${end.x} ${end.y} Z`
}

/**
 * Prize-wheel/spinner selection animation (spec: wheel).
 * The winner is pre-decided by the server; this only reveals it by landing the
 * pointer on the matching segment. No network wait, no client-side random pick.
 */
export function SpinnerWheelSelectionAnimation({
  pool,
  cardsByIssueId,
  winnerThreadId,
  isRolling,
  reducedMotion,
}: SpinnerWheelSelectionAnimationProps) {
  const ref = useRef<HTMLDivElement>(null)
  const [rotation, setRotation] = useState(0)
  const [settled, setSettled] = useState(reducedMotion || !isRolling)

  useEffect(() => {
    ref.current?.focus({ preventScroll: true })
  }, [])

  const segments = useMemo(() => pool.map((thread, index) => {
    const card = thread.issue_id != null ? cardsByIssueId.get(thread.issue_id) : undefined
    return { thread, card, index, label: segmentLabel(thread, card) }
  }), [pool, cardsByIssueId])

  const winnerIndex = useMemo(() => {
    if (winnerThreadId == null) return -1
    return pool.findIndex((thread) => thread.id === winnerThreadId)
  }, [pool, winnerThreadId])

  const count = Math.max(segments.length, 1)
  const slice = 360 / count
  // Pointer is at top. Rotate wheel so winner segment center lands at top.
  const winnerCenter = winnerIndex >= 0 ? winnerIndex * slice + slice / 2 : 0
  const targetRotation = winnerIndex >= 0 ? 360 * 2 + (360 - winnerCenter) : 0

  useEffect(() => {
    if (reducedMotion) {
      setRotation(targetRotation)
      setSettled(true)
      return
    }
    setRotation(0)
    setSettled(false)
    // Two rAFs so the initial 0deg rotation paints before the transition target.
    let raf2 = 0
    const raf1 = requestAnimationFrame(() => {
      raf2 = requestAnimationFrame(() => {
        setRotation(targetRotation)
      })
    })
    const done = window.setTimeout(() => setSettled(true), 1650)
    return () => {
      cancelAnimationFrame(raf1)
      cancelAnimationFrame(raf2)
      window.clearTimeout(done)
    }
  }, [reducedMotion, targetRotation])

  const winnerThread = winnerIndex >= 0 ? pool[winnerIndex] : undefined
  const winnerCard = winnerThread?.issue_id != null ? cardsByIssueId.get(winnerThread.issue_id) : undefined
  const announce = settled || !isRolling
    ? `Selected: ${winnerLabel(winnerThread, winnerCard)}`
    : 'Spinning the prize wheel…'

  const size = 320
  const cx = size / 2
  const cy = size / 2
  const radius = 148

  return (
    <div
      ref={ref}
      className="roll-selection-wheel"
      data-testid="selection-wheel"
      data-selection-animation="wheel"
      data-rolling={isRolling ? 'true' : 'false'}
      data-selected-thread-id={winnerThreadId ?? ''}
      role="status"
      aria-live="polite"
      aria-atomic="true"
      aria-busy={isRolling}
      aria-label="Prize wheel selection animation"
      tabIndex={-1}
    >
      <div className="roll-selection-wheel-frame">
        <div className="roll-selection-wheel-pointer" aria-hidden="true" data-testid="selection-wheel-pointer">
          <svg width="28" height="28" viewBox="0 0 24 24" focusable="false">
            <path d="M12 22 5 9h14l-7 13Z" fill="var(--theme-comic-accent)" stroke="var(--theme-bg-page)" strokeWidth="1.5" />
          </svg>
        </div>
        <svg
          className="roll-selection-wheel-svg"
          viewBox={`0 0 ${size} ${size}`}
          width={size}
          height={size}
          aria-hidden="true"
          focusable="false"
        >
          <g
            data-testid="selection-wheel-rotor"
            style={{
              transformOrigin: `${cx}px ${cy}px`,
              transform: `rotate(${rotation}deg)`,
              transition: reducedMotion ? 'none' : 'transform 1600ms cubic-bezier(0.12, 0.8, 0.08, 1)',
            }}
          >
            <circle cx={cx} cy={cy} r={radius + 4} fill="var(--theme-border)" />
            {segments.map(({ thread, label, index }) => {
              const startAngle = index * slice
              const endAngle = startAngle + slice
              const isWinner = index === winnerIndex
              const mid = startAngle + slice / 2
              const textPos = polarToCartesian(cx, cy, radius * 0.68, mid)
              const textRotate = mid
              const flip = textRotate > 90 && textRotate < 270
              const finalRotate = flip ? textRotate + 180 : textRotate
              // A single segment has no neighbors to separate; keep it a full ring.
              const gap = count === 1 ? 0 : 0.6
              return (
                <g key={thread.id} data-testid="selection-wheel-segment" data-thread-id={thread.id} data-selected={isWinner ? 'true' : 'false'}>
                  <path
                    d={describeSlice(cx, cy, radius, startAngle + gap, endAngle - gap)}
                    fill={isWinner ? 'var(--theme-primary-action)' : index % 2 === 0 ? 'var(--theme-bg-panel)' : 'var(--theme-bg-hover)'}
                    stroke={isWinner ? 'var(--theme-comic-accent)' : 'var(--theme-bg-page)'}
                    strokeWidth={isWinner ? 3 : 1.5}
                  />
                  <text
                    x={textPos.x}
                    y={textPos.y}
                    textAnchor="middle"
                    dominantBaseline="middle"
                    transform={`rotate(${finalRotate} ${textPos.x} ${textPos.y})`}
                    fill={isWinner ? 'var(--theme-primary-action-text)' : 'var(--theme-text-primary)'}
                    fontSize={count > 16 ? '9' : count > 10 ? '10' : '12'}
                    fontWeight={isWinner ? '800' : '600'}
                  >
                    {label}
                  </text>
                </g>
              )
            })}
            <circle cx={cx} cy={cy} r={26} fill="var(--theme-bg-nav)" stroke="var(--theme-border)" strokeWidth="2" />
            <circle cx={cx} cy={cy} r={10} fill="var(--theme-comic-accent)" />
          </g>
        </svg>
      </div>
      <div className="roll-selection-wheel-status" data-testid="selection-wheel-status">
        <span className="roll-selection-wheel-status-label">
          {isRolling && !settled ? 'Spinning…' : 'Picked'}
        </span>
        <span className="roll-selection-wheel-status-result">{winnerLabel(winnerThread, winnerCard)}</span>
      </div>
      <span className="sr-only">{announce}</span>
    </div>
  )
}
