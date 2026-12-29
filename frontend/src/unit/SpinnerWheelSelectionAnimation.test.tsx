import { render, screen } from '../test/renderWithQueryClient'
import { describe, expect, it } from 'vitest'
import { SpinnerWheelSelectionAnimation } from '../pages/RollPage/selectionAnimations/SpinnerWheelSelectionAnimation'
import type { IssueCard } from '../services/issueCardsApi'
import type { RollPoolThread } from '../types/roll'

function makePool(count: number): RollPoolThread[] {
  return Array.from({ length: count }, (_, index) => {
    const n = index + 1
    return {
      id: n,
      title: `Series ${n}`,
      issue_id: n * 10,
      issue_number: String(n),
    }
  })
}

function makeCards(pool: RollPoolThread[]): Map<number, IssueCard> {
  return new Map(
    pool.map((thread) => [
      thread.issue_id!,
      {
        issue_id: thread.issue_id!,
        thread_id: thread.id,
        thread_title: thread.title,
        issue_number: thread.issue_number ?? '1',
        status: 'unread',
        mapping_state: 'unmapped',
        has_confirmed_identity: false,
        cover_image_url: null,
      } satisfies IssueCard,
    ]),
  )
}

describe('SpinnerWheelSelectionAnimation (#8121)', () => {
  it('renders pool candidates as wheel segments and marks the pre-decided winner', () => {
    const pool = makePool(7)
    render(
      <SpinnerWheelSelectionAnimation
        pool={pool}
        cardsByIssueId={makeCards(pool)}
        winnerThreadId={3}
        isRolling={true}
        reducedMotion={false}
      />,
    )

    const wheel = screen.getByTestId('selection-wheel')
    expect(wheel).toHaveAttribute('data-selection-animation', 'wheel')
    expect(wheel).toHaveAttribute('data-selected-thread-id', '3')

    const segments = screen.getAllByTestId('selection-wheel-segment')
    expect(segments).toHaveLength(7)

    const selected = segments.filter((segment) => segment.getAttribute('data-selected') === 'true')
    expect(selected).toHaveLength(1)
    expect(selected[0]).toHaveAttribute('data-thread-id', '3')

    expect(screen.getByTestId('selection-wheel-status')).toHaveTextContent('Series 3')
    expect(screen.getByTestId('selection-wheel-status')).toHaveTextContent('#3')
    expect(screen.getByTestId('selection-wheel-pointer')).toBeInTheDocument()
  })

  it('shows the pre-decided winner in reduced-motion mode without spinning', () => {
    const pool = makePool(5)
    render(
      <SpinnerWheelSelectionAnimation
        pool={pool}
        cardsByIssueId={makeCards(pool)}
        winnerThreadId={4}
        isRolling={true}
        reducedMotion={true}
      />,
    )

    const wheel = screen.getByTestId('selection-wheel')
    expect(wheel).toHaveAttribute('data-selected-thread-id', '4')
    const rotor = screen.getByTestId('selection-wheel-rotor')
    // No animated transition in reduced motion.
    expect(rotor.getAttribute('style')).toContain('transition: none')

    const selected = screen.getAllByTestId('selection-wheel-segment').filter(
      (segment) => segment.getAttribute('data-selected') === 'true',
    )
    expect(selected).toHaveLength(1)
    expect(selected[0]).toHaveAttribute('data-thread-id', '4')
    expect(screen.getByTestId('selection-wheel-status')).toHaveTextContent('Series 4')
  })

  it('renders a full-circle segment for a single-candidate pool (#8252 review)', () => {
    const pool = makePool(1)
    const { container } = render(
      <SpinnerWheelSelectionAnimation
        pool={pool}
        cardsByIssueId={makeCards(pool)}
        winnerThreadId={1}
        isRolling={false}
        reducedMotion={true}
      />,
    )

    const segments = screen.getAllByTestId('selection-wheel-segment')
    expect(segments).toHaveLength(1)
    expect(segments[0]).toHaveAttribute('data-thread-id', '1')
    expect(segments[0]).toHaveAttribute('data-selected', 'true')

    // The single segment must render as a real full-circle path (two arcs), not a
    // degenerate zero-length arc.
    const path = container.querySelector('[data-testid="selection-wheel-segment"] path')
    expect(path).not.toBeNull()
    const d = path?.getAttribute('d') ?? ''
    expect(d).not.toContain('NaN')
    // Two arc commands form the full circle.
    expect(d.match(/ A /g)).toHaveLength(2)
    expect(screen.getByTestId('selection-wheel-status')).toHaveTextContent('Series 1')
  })
})
