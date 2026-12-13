import { render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import type { DiceFaceArt } from '../components/diceTypes'
import { RollDiceButton } from '../pages/RollPage/components/RollDiceButton'

vi.mock('../components/LazyDice3D', () => ({ default: () => <div data-testid="dice" /> }))

const coveredFace: DiceFaceArt[] = [
  {
    face: 1,
    issueId: 11,
    threadId: 7,
    coverUrl: null,
    identityLabel: 'A Very Long Comic Series Title That Would Truncate #123',
  },
]

describe('Roll die caption (#6177)', () => {
  it('keeps the exact issue number outside the truncating title line', () => {
    render(
      <RollDiceButton
        sides={6}
        value={1}
        isRolling={false}
        hasRolled={false}
        faceArt={coveredFace}
        onRoll={vi.fn()}
      />,
    )

    expect(screen.getByText('A Very Long Comic Series Title That Would Truncate')).toHaveClass(
      'roll-dice-caption-title-text',
    )
    expect(screen.getByText('#123')).toHaveClass('roll-dice-caption-issue')
    expect(screen.getByTestId('roll-dice-caption')).toHaveTextContent(
      'A Very Long Comic Series Title That Would Truncate #123',
    )
  })

  it('shows a caption without an issue suffix as one title line', () => {
    render(
      <RollDiceButton
        sides={2}
        value={1}
        isRolling={false}
        hasRolled={false}
        faceArt={[{ face: 1, issueId: 0, threadId: 7, coverUrl: null, identityLabel: 'Face 1 is unused' }]}
        onRoll={vi.fn()}
      />,
    )

    expect(screen.getByText('Face 1 is unused')).toHaveClass('roll-dice-caption-title-text')
    expect(document.querySelector('.roll-dice-caption-issue')).toBeNull()
  })
})
