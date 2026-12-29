import { useMemo } from 'react'
import type { IssueCard } from '../../../services/issueCardsApi'
import type { RollPoolThread } from '../../../types/roll'
import { SelectionAnimationPlaceholder } from './SelectionAnimationPlaceholder'
import { SpinnerWheelSelectionAnimation } from './SpinnerWheelSelectionAnimation'
import type { SelectionAnimationChoice } from './types'

interface Props {
  animation: SelectionAnimationChoice
  pool: RollPoolThread[]
  cardItems: IssueCard[]
  winnerThreadId: number | null
  isRolling: boolean
  reducedMotion: boolean
}

/** Picks the real animation component for a non-die selection. */
export function SelectionAnimationSlot({ animation, pool, cardItems, winnerThreadId, isRolling, reducedMotion }: Props) {
  const cardsByIssueId = useMemo(() => new Map(cardItems.map((card) => [card.issue_id, card])), [cardItems])
  if (animation.id === 'wheel') {
    return <SpinnerWheelSelectionAnimation pool={pool} cardsByIssueId={cardsByIssueId} winnerThreadId={winnerThreadId} isRolling={isRolling} reducedMotion={reducedMotion} />
  }
  if (animation.id === 'die') return null
  return <SelectionAnimationPlaceholder animation={animation.id} isRolling={isRolling} />
}
