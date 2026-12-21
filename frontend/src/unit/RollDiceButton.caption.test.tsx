import { render, screen } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import type { DiceFaceArt } from '../components/diceTypes'
import { RollDiceButton } from '../pages/RollPage/components/RollDiceButton'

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
  it.each(['{Enter}', '[Space]'])('reaches the die by Tab and rolls once with %s', async (key) => {
    const user = userEvent.setup()
    const onRoll = vi.fn()
    render(<RollDiceButton sides={20} value={1} isRolling={false} hasRolled={false}
      DieRenderer={() => null} onRoll={onRoll} />)
    const die = screen.getByRole('button', { name: 'Roll the d20' })
    await user.tab()
    expect(die).toHaveFocus()
    await user.keyboard(key)
    expect(onRoll).toHaveBeenCalledTimes(1)
  })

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

  it('names a ranked action, its target and its reason in the lower third', () => {
    const faceArt: DiceFaceArt[] = [
      { face: 1, issueId: 11, threadId: 7, coverUrl: null, identityLabel: 'Saga #7' },
      {
        face: 2,
        issueId: null,
        threadId: null,
        coverUrl: null,
        action: {
          kind: 'deep-cut',
          target: { issueId: 11, identityLabel: 'Saga #7', reason: 'oldest last read' },
        },
      },
    ]
    render(
      <RollDiceButton
        sides={6}
        value={2}
        isRolling={false}
        hasRolled
        faceArt={faceArt}
        onRoll={vi.fn()}
      />,
    )

    const caption = screen.getByTestId('roll-dice-caption')
    expect(caption).toHaveAttribute('data-face-kind', 'action')
    expect(caption).toHaveAttribute('data-action-kind', 'deep-cut')
    expect(caption).toHaveTextContent('Face 2 of 6')
    expect(caption).toHaveTextContent('Deep Cut')
    expect(caption).toHaveTextContent('Saga #7')
    expect(screen.getByText('Deep Cut')).toHaveClass('roll-dice-caption-title-text')
    expect(screen.getByText('Deep Cut').closest('.roll-dice-caption-title'))
      .toHaveAttribute('data-face-kind', 'action')
    expect(screen.getByTestId('main-die-3d')).toHaveAccessibleName(
      'Roll the d6. Deep Cut: Saga #7, oldest last read',
    )
  })

})
