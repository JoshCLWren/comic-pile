import { act, screen } from '@testing-library/react'
import { render } from '../test/renderWithQueryClient'
import { afterEach, describe, expect, it, vi } from 'vitest'

import { DeckSelectionAnimation } from '../pages/RollPage/selectionAnimations/DeckSelectionAnimation'

const winner = {
  threadId: 42,
  issueId: 420,
  title: 'Saga',
  issueNumber: '7',
}

const pool = [
  { id: 41, title: 'Other Comic', issue_id: 410, issue_number: '1' },
  { id: 42, title: 'Saga', issue_id: 420, issue_number: '7' },
  { id: 43, title: 'Third Comic', issue_id: 430, issue_number: '2' },
]

const cardItems = [
  { issue_id: 420, thread_title: 'Saga', issue_number: '7', cover_image_url: null },
]

describe('DeckSelectionAnimation', () => {
  afterEach(() => {
    vi.useRealTimers()
  })

  it('renders the pre-decided winner face up in reduced motion', () => {
    render(
      <DeckSelectionAnimation
        pool={pool}
        cardItems={cardItems}
        winner={winner}
        isRolling={true}
        reducedMotion={true}
      />,
    )

    const animation = screen.getByTestId('selection-deck-animation')
    expect(animation.getAttribute('data-selection-animation')).toBe('deck')
    expect(animation.getAttribute('data-winner-thread-id')).toBe('42')
    expect(animation.getAttribute('data-winner-issue-id')).toBe('420')
    expect(animation.getAttribute('data-drawn')).toBe('true')
    expect(screen.getByTestId('selection-deck-drawn-title').textContent).toBe('Saga')
    expect(screen.getByTestId('selection-deck-drawn-issue').textContent).toBe('#7')
    expect(screen.getByText('Selected: Saga #7')).toBeTruthy()
  })

  it('shuffles decoratively then reveals the pre-decided winner', () => {
    vi.useFakeTimers()
    render(
      <DeckSelectionAnimation
        pool={pool}
        cardItems={cardItems}
        winner={winner}
        isRolling={true}
        reducedMotion={false}
      />,
    )

    expect(screen.getByTestId('selection-deck-animation').getAttribute('data-drawn')).toBe('false')
    expect(screen.getByText('Shuffling the deck…')).toBeTruthy()

    act(() => {
      vi.advanceTimersByTime(700)
    })

    expect(screen.getByTestId('selection-deck-animation').getAttribute('data-drawn')).toBe('true')
    expect(screen.getByTestId('selection-deck-drawn-title').textContent).toBe('Saga')
    expect(screen.getByText('Selected: Saga #7')).toBeTruthy()
  })
})
