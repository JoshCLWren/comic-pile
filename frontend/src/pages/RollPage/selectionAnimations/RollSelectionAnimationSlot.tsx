import { useMemo } from 'react'
import type { IssueCard } from '../../../services/issueCardsApi'
import type { RollPoolThread } from '../../../types/roll'
import type { NonDieSelectionAnimation } from './types'
import { DeckSelectionAnimation } from './DeckSelectionAnimation'
import { LongboxFlipAnimation } from './LongboxFlipAnimation'
import { GridHighlightAnimation } from './GridHighlightAnimation'
import { SelectionAnimationPlaceholder } from './SelectionAnimationPlaceholder'
import { SpinnerWheelSelectionAnimation } from './SpinnerWheelSelectionAnimation'

interface Winner {
  threadId: number
  issueId: number | null
  title: string
  issueNumber: string | null
}

export function RollSelectionAnimationSlot({
  animationId,
  isRolling,
  winner,
  pool,
  cardItems,
  reducedMotion = false,
  winnerThreadId = null,
}: {
  animationId: NonDieSelectionAnimation
  isRolling: boolean
  winner: Winner | null
  pool: RollPoolThread[]
  cardItems: IssueCard[]
  reducedMotion?: boolean
  winnerThreadId?: number | null
}) {
  const cardsByIssueId = useMemo(
    () => new Map(cardItems.map((card) => [card.issue_id, card])),
    [cardItems],
  )

  if (animationId === 'wheel') {
    return (
      <SpinnerWheelSelectionAnimation
        pool={pool}
        cardsByIssueId={cardsByIssueId}
        winnerThreadId={winnerThreadId ?? winner?.threadId ?? null}
        isRolling={isRolling}
        reducedMotion={reducedMotion}
      />
    )
  }

  if (animationId === 'deck' && winner) {
    return (
      <DeckSelectionAnimation
        pool={pool}
        cardItems={cardItems}
        winner={winner}
        isRolling={isRolling}
        reducedMotion={reducedMotion}
      />
    )
  }

  if (animationId === 'longbox' && winner) {
    return (
      <LongboxFlipAnimation
        candidates={pool.map((thread) => {
          const card = thread.issue_id != null ? cardsByIssueId.get(thread.issue_id) : undefined
          return {
            threadId: thread.id,
            issueId: thread.issue_id ?? null,
            title: card?.thread_title ?? thread.title,
            issueNumber: card?.issue_number ?? thread.issue_number ?? null,
            coverUrl: card?.cover_image_url ?? null,
          }
        })}
        winnerThreadId={winner.threadId}
        winnerIssueId={winner.issueId}
        isRolling={isRolling}
        resultLabel={winner.issueNumber ? `${winner.title} #${winner.issueNumber}` : winner.title}
      />
    )
  }
  if (animationId === 'grid' && winner) {
    return (
      <GridHighlightAnimation
        candidates={pool.map((thread) => {
          const card = thread.issue_id != null ? cardsByIssueId.get(thread.issue_id) : undefined
          return {
            threadId: thread.id,
            title: card?.thread_title ?? thread.title,
            issueNumber: `${card?.issue_number ?? thread.issue_number ?? ''}` || null,
            coverImageUrl: card?.cover_image_url ?? null,
          }
        })}
        winnerThreadId={winner.threadId}
        reducedMotion={reducedMotion}
        isRolling={isRolling}
        resultLabel={winner.issueNumber ? `${winner.title} #${winner.issueNumber}` : winner.title}
      />
    )
  }
  return <SelectionAnimationPlaceholder animation={animationId} isRolling={isRolling} />
}
