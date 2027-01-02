import { useEffect, useMemo, useState, type CSSProperties } from 'react'
import type { IssueCard } from '../services/issueCardsApi'
import type { RollPoolThread } from '../types/roll'
import type { NonDieSelectionAnimation } from '../pages/RollPage/selectionAnimations'
import { DeckSelectionAnimation } from '../pages/RollPage/selectionAnimations/DeckSelectionAnimation'
import { GridHighlightAnimation } from '../pages/RollPage/selectionAnimations/GridHighlightAnimation'
import { LongboxFlipAnimation } from '../pages/RollPage/selectionAnimations/LongboxFlipAnimation'
import { SpinnerWheelSelectionAnimation } from '../pages/RollPage/selectionAnimations/SpinnerWheelSelectionAnimation'
import { useMatchMedia } from '../utils/responsive'

const PREVIEW_CARDS: IssueCard[] = [
  { issue_id: 101, thread_id: 1, thread_title: 'Planetary', issue_number: '1', status: 'unread', mapping_state: 'unmapped', has_confirmed_identity: false, cover_image_url: null },
  { issue_id: 202, thread_id: 2, thread_title: 'Saga', issue_number: '4', status: 'unread', mapping_state: 'unmapped', has_confirmed_identity: false, cover_image_url: null },
  { issue_id: 303, thread_id: 3, thread_title: 'Paper Girls', issue_number: '7', status: 'unread', mapping_state: 'unmapped', has_confirmed_identity: false, cover_image_url: null },
  { issue_id: 404, thread_id: 4, thread_title: 'Watchmen', issue_number: '2', status: 'unread', mapping_state: 'unmapped', has_confirmed_identity: false, cover_image_url: null },
  { issue_id: 505, thread_id: 5, thread_title: 'Hellboy', issue_number: '3', status: 'unread', mapping_state: 'unmapped', has_confirmed_identity: false, cover_image_url: null },
]

const PREVIEW_POOL: RollPoolThread[] = PREVIEW_CARDS.map((card) => ({
  id: card.thread_id,
  title: card.thread_title,
  issue_id: card.issue_id,
  issue_number: card.issue_number,
}))

const WINNER_INDEX = 2

const PREVIEW_DURATION_MS: Record<NonDieSelectionAnimation, number> = {
  wheel: 1750,
  longbox: 1000,
  deck: 750,
  grid: 1550,
}

/**
 * Play one unlocked non-die selection animation with sample data so a reader
 * can see and verify it from Settings without changing Roll state.
 */
export function SelectionAnimationPreview({ animation }: { animation: NonDieSelectionAnimation }) {
  const reducedMotion = useMatchMedia('(prefers-reduced-motion: reduce)')
  const [isRolling, setIsRolling] = useState(!reducedMotion)
  const cardsByIssueId = useMemo(
    () => new Map(PREVIEW_CARDS.map((card) => [card.issue_id, card])),
    [],
  )

  useEffect(() => {
    if (reducedMotion) {
      setIsRolling(false)
      return
    }
    setIsRolling(true)
    const timer = window.setTimeout(() => setIsRolling(false), PREVIEW_DURATION_MS[animation])
    return () => window.clearTimeout(timer)
  }, [animation, reducedMotion])

  const winner = PREVIEW_POOL[WINNER_INDEX]
  if (!winner) return null
  const winnerCard = winner.issue_id != null ? cardsByIssueId.get(winner.issue_id) : undefined
  const winnerTitle = winnerCard?.thread_title ?? winner.title
  const winnerIssueNumber = winnerCard?.issue_number ?? winner.issue_number ?? ''
  const resultLabel = winnerIssueNumber ? `${winnerTitle} #${winnerIssueNumber}` : winnerTitle

  // SAFETY: `--roll-hero-size` is a custom CSS property accepted by React's
  // CSSProperties index signature; this keeps the preview within a Settings panel.
  const style = { '--roll-hero-size': '280px' } as CSSProperties

  return (
    <div
      className="flex min-w-0 flex-col items-center gap-3"
      style={style}
      data-testid="selection-animation-preview"
      data-preview-animation={animation}
    >
      <p className="text-center text-xs text-[var(--theme-text-muted)]">
        Sample preview · this does not roll or change your place.
      </p>
      {animation === 'wheel' ? (
        <SpinnerWheelSelectionAnimation
          pool={PREVIEW_POOL}
          cardsByIssueId={cardsByIssueId}
          winnerThreadId={winner.id}
          isRolling={isRolling}
          reducedMotion={reducedMotion}
        />
      ) : null}
      {animation === 'longbox' ? (
        <LongboxFlipAnimation
          candidates={PREVIEW_POOL.map((thread) => {
            const card = thread.issue_id != null ? cardsByIssueId.get(thread.issue_id) : undefined
            return {
              threadId: thread.id,
              issueId: thread.issue_id ?? null,
              title: card?.thread_title ?? thread.title,
              issueNumber: card?.issue_number ?? thread.issue_number ?? null,
              coverUrl: card?.cover_image_url ?? null,
            }
          })}
          winnerThreadId={winner.id}
          winnerIssueId={winner.issue_id ?? null}
          isRolling={isRolling}
          resultLabel={resultLabel}
        />
      ) : null}
      {animation === 'deck' ? (
        <DeckSelectionAnimation
          pool={PREVIEW_POOL}
          cardItems={PREVIEW_CARDS}
          winner={{
            threadId: winner.id,
            issueId: winner.issue_id ?? null,
            title: winnerTitle,
            issueNumber: winnerIssueNumber || null,
          }}
          isRolling={isRolling}
          reducedMotion={reducedMotion}
        />
      ) : null}
      {animation === 'grid' ? (
        <GridHighlightAnimation
          candidates={PREVIEW_POOL.map((thread) => {
            const card = thread.issue_id != null ? cardsByIssueId.get(thread.issue_id) : undefined
            return {
              threadId: thread.id,
              title: card?.thread_title ?? thread.title,
              issueNumber: card?.issue_number ?? thread.issue_number ?? null,
              coverImageUrl: card?.cover_image_url ?? null,
            }
          })}
          winnerThreadId={winner.id}
          reducedMotion={reducedMotion}
          isRolling={isRolling}
          resultLabel={resultLabel}
        />
      ) : null}
    </div>
  )
}
