import type { NonDieSelectionAnimation } from './types'
import { DeckSelectionAnimation } from './DeckSelectionAnimation'
import { LongboxFlipAnimation } from './LongboxFlipAnimation'
import { GridHighlightAnimation } from './GridHighlightAnimation'
import { SelectionAnimationPlaceholder } from './SelectionAnimationPlaceholder'

interface PoolThread {
  id: number
  issue_id?: number | null
  title: string
  issue_number?: string | null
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

export function RollSelectionAnimationSlot({
  animationId,
  isRolling,
  winner,
  pool,
  cardItems,
  reducedMotion = false,
}: {
  animationId: NonDieSelectionAnimation
  isRolling: boolean
  winner: Winner | null
  pool: PoolThread[]
  cardItems: CardItem[]
  reducedMotion?: boolean
}) {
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
          const card = thread.issue_id != null ? cardItems.find((c) => c.issue_id === thread.issue_id) : undefined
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
  if (animationId === 'grid') {
    return (
      <GridHighlightAnimation
        candidates={pool.map((thread) => {
          const card = thread.issue_id != null ? cardItems.find((c) => c.issue_id === thread.issue_id) : undefined
          return {
            threadId: thread.id,
            title: card?.thread_title ?? thread.title,
            issueNumber: `${card?.issue_number ?? thread.issue_number ?? ''}` || null,
            coverImageUrl: card?.cover_image_url ?? null,
          }
        })}
        winnerThreadId={winner?.threadId ?? null}
        reducedMotion={reducedMotion}
        isRolling={isRolling}
        resultLabel={winner ? (winner.issueNumber ? `${winner.title} #${winner.issueNumber}` : winner.title) : null}
      />
    )
  }
  return <SelectionAnimationPlaceholder animation={animationId} isRolling={isRolling} />
}
