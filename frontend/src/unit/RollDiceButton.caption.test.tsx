import { act, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import type { DiceFaceArt } from '../components/diceTypes'
import { RollDiceButton } from '../pages/RollPage/components/RollDiceButton'

interface DicePreviewHolder {
  handler: ((face: number | null) => void) | null
  idlePaused: boolean
}

const dicePreview = vi.hoisted((): DicePreviewHolder => ({
  handler: null,
  idlePaused: false,
}))

vi.mock('../components/LazyDice3D', () => ({
  default: (props: { onPreviewFace?: (face: number | null) => void; idlePaused?: boolean }) => {
    dicePreview.handler = props.onPreviewFace ?? null
    dicePreview.idlePaused = props.idlePaused ?? false
    return <div data-testid="dice" />
  },
}))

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
      'Roll the dice. Deep Cut: Saga #7, oldest last read',
    )
  })

  it('updates the caption when the idle die previews an action, with no truncated action title', () => {
    const faceArt: DiceFaceArt[] = [
      { face: 1, issueId: 11, threadId: 7, coverUrl: null, identityLabel: 'Saga #7' },
      { face: 3, issueId: null, coverUrl: null, action: { kind: 'roll-again' } },
    ]
    render(
      <RollDiceButton
        sides={20}
        value={1}
        isRolling={false}
        hasRolled={false}
        faceArt={faceArt}
        onRoll={vi.fn()}
      />,
    )

    act(() => dicePreview.handler?.(3))

    const caption = screen.getByTestId('roll-dice-caption')
    expect(caption).toHaveAttribute('data-face-kind', 'action')
    expect(caption).toHaveTextContent('Face 3 of 20')
    expect(caption).toHaveTextContent('Roll Again')
    expect(screen.getByText('Roll Again')).toHaveClass('roll-dice-caption-title-text')
    expect(screen.getByText('Roll Again').closest('.roll-dice-caption-title'))
      .toHaveAttribute('data-face-kind', 'action')
    // The action title is never ellipsized; only optional target detail may truncate.
    expect(document.querySelector('.roll-dice-caption-action-target')).toBeNull()
    expect(screen.getByTestId('main-die-3d')).toHaveAccessibleName(
      'Roll the dice. Roll Again: roll this die again',
    )
  })

  it('pauses the idle showcase and names the action face when the Roll button is keyboard-focused', async () => {
    const user = userEvent.setup()
    const faceArt: DiceFaceArt[] = [
      { face: 1, issueId: 11, threadId: 7, coverUrl: null, identityLabel: 'Saga #7' },
      {
        face: 2,
        issueId: null,
        threadId: null,
        coverUrl: null,
        action: {
          kind: 'finish-him',
          target: { issueId: 11, identityLabel: 'Saga #7', reason: 'closest to finishing' },
        },
      },
    ]
    const onRoll = vi.fn()
    render(
      <RollDiceButton
        sides={6}
        value={1}
        isRolling={false}
        hasRolled={false}
        faceArt={faceArt}
        onRoll={onRoll}
      />,
    )

    await user.tab()
    const button = screen.getByTestId('main-die-3d')
    expect(button).toHaveFocus()
    expect(dicePreview.idlePaused).toBe(true)

    act(() => dicePreview.handler?.(2))

    const caption = screen.getByTestId('roll-dice-caption')
    expect(caption).toHaveAttribute('data-face-kind', 'action')
    expect(caption).toHaveAttribute('data-action-kind', 'finish-him')
    expect(caption).toHaveTextContent('Face 2 of 6')
    expect(caption).toHaveTextContent('Finish Him!')
    expect(caption).toHaveTextContent('Saga #7')
    expect(screen.getByText('Finish Him!')).toHaveClass('roll-dice-caption-title-text')
    expect(button).toHaveAccessibleName(
      'Roll the dice. Finish Him!: Saga #7, closest to finishing',
    )

    await user.keyboard('{Enter}')
    expect(onRoll).toHaveBeenCalledTimes(1)
  })
})
