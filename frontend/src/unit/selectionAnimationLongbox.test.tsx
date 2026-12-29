import { render, screen } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import { LongboxFlipAnimation } from '../pages/RollPage/selectionAnimations/LongboxFlipAnimation'

const candidates = [
  { threadId: 1, issueId: 101, title: 'Alpha', issueNumber: '1', coverUrl: null },
  { threadId: 2, issueId: 102, title: 'Beta', issueNumber: '2', coverUrl: null },
  { threadId: 3, issueId: 103, title: 'Gamma', issueNumber: '3', coverUrl: null },
]

describe('LongboxFlipAnimation', () => {
  it('reveals the pre-decided winner without dice language', () => {
    render(
      <LongboxFlipAnimation
        candidates={candidates}
        winnerThreadId={2}
        winnerIssueId={102}
        isRolling={true}
        resultLabel="Beta #2"
      />,
    )

    const animation = screen.getByTestId('roll-longbox-animation')
    expect(animation).toHaveAttribute('data-selection-animation', 'longbox')
    expect(animation).toHaveAttribute('data-rolling', 'true')
    expect(animation).toHaveAttribute('aria-busy', 'true')

    expect(screen.getByTestId('roll-longbox-result')).toHaveTextContent('Revealing your pick…')
    expect(screen.getByTestId('roll-longbox-result')).toHaveTextContent('Beta')
    expect(screen.getByTestId('roll-longbox-result')).toHaveTextContent('Issue #2')

    // The pulled-forward winner is present and names the winner.
    const winner = screen.getByTestId('roll-longbox-winner')
    expect(winner).toBeInTheDocument()

    // Understandable without dice knowledge.
    expect(animation).not.toHaveTextContent(/die|dice|d6|d20/i)
  })

  it('shows the settled winner label after rolling stops', () => {
    render(
      <LongboxFlipAnimation
        candidates={candidates}
        winnerThreadId={3}
        winnerIssueId={103}
        isRolling={false}
        resultLabel="Gamma #3"
      />,
    )

    expect(screen.getByTestId('roll-longbox-animation')).toHaveAttribute('data-rolling', 'false')
    expect(screen.getByTestId('roll-longbox-result')).toHaveTextContent('Your pick')
    expect(screen.getByTestId('roll-longbox-result')).toHaveTextContent('Gamma')
    expect(screen.getByTestId('roll-longbox-result')).toHaveTextContent('Issue #3')
  })

  it('falls back to the result label when the winner is not in the candidate list', () => {
    render(
      <LongboxFlipAnimation
        candidates={candidates}
        winnerThreadId={99}
        winnerIssueId={999}
        isRolling={false}
        resultLabel="Mystery Comic #7"
      />,
    )

    expect(screen.getByTestId('roll-longbox-result')).toHaveTextContent('Mystery Comic #7')
    expect(screen.getByTestId('roll-longbox-winner')).toBeInTheDocument()
  })
})
