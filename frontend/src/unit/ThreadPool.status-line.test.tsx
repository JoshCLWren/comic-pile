import { fireEvent, render, screen, within } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { ThreadPool } from '../pages/RollPage/components/ThreadPool'
import type { RollPoolThread } from '../types/roll'

type ThreadPoolProps = Parameters<typeof ThreadPool>[0]

function poolOf(count: number): RollPoolThread[] {
  return Array.from({ length: count }, (_, index) => ({
    id: index + 1,
    title: `Series ${index + 1}`,
    issue_number: '1',
  }))
}

function snoozed(count: number) {
  return Array.from({ length: count }, (_, index) => ({ id: 100 + index, title: `Snoozed ${index + 1}` }))
}

const baseProps: ThreadPoolProps = {
  pool: poolOf(12),
  dieSize: 12,
  maxDie: 20,
  isRatingView: false,
  selectedThreadId: null,
  snoozedThreads: [],
  snoozedExpanded: false,
  onThreadClick: () => {},
  onUnsnooze: () => {},
  onToggleSnoozed: () => {},
  unsnoozeIsPending: false,
}

function renderPool(overrides: Partial<ThreadPoolProps> = {}) {
  render(
    <MemoryRouter>
      <ThreadPool {...baseProps} {...overrides} />
    </MemoryRouter>,
  )
  return screen.getByTestId('roll-status-line')
}

describe('Roll status line (#6940)', () => {
  it('reads as one neutral count when nothing special applies', () => {
    const line = renderPool()

    expect(line).toHaveTextContent('12 comics in this roll')
    expect(within(line).queryByTestId('roll-status-snoozed-offset')).not.toBeInTheDocument()
    expect(within(line).queryByTestId('roll-status-max-die')).not.toBeInTheDocument()
    expect(line.querySelector('[data-smaller-than-die]')).toBeNull()
    // The die size lives in the size selector, not in the status copy.
    expect(line).not.toHaveTextContent('d12')
    const candidates = screen.getByTestId('roll-candidates-trigger')
    expect(candidates).toHaveAccessibleName('Comics in this roll (12)')
    expect(within(candidates).getByText('(12)')).toHaveClass('sr-only')
  })

  it('shows the snoozed offset only when snoozes push the pool past the die', () => {
    const line = renderPool({ snoozedThreads: snoozed(4) })

    expect(within(line).getByTestId('roll-status-snoozed-offset')).toHaveTextContent('+4 snoozed offset')
    expect(line).toHaveTextContent('12 comics in this roll')
  })

  it('hides the offset when snoozes still leave the pool within the die', () => {
    const line = renderPool({ pool: poolOf(6), snoozedThreads: snoozed(2) })

    expect(within(line).queryByTestId('roll-status-snoozed-offset')).not.toBeInTheDocument()
  })

  it('keeps the max-size explanation discoverable at the top die', () => {
    const line = renderPool({ pool: poolOf(20), dieSize: 20, snoozedThreads: snoozed(1) })

    const maxDie = within(line).getByTestId('roll-status-max-die')
    expect(within(maxDie).getByText('Max die')).not.toBeVisible()
    fireEvent.click(within(line).getByText('Roll details'))
    expect(within(maxDie).getByText('Max die')).toBeVisible()
    expect(maxDie).toHaveTextContent("The roll is at max size (d20), so snoozing won't increase it further.")
  })

  it('does not show the max-size notice below the top die or without snoozes', () => {
    expect(within(renderPool({ snoozedThreads: snoozed(1) })).queryByTestId('roll-status-max-die')).not.toBeInTheDocument()
  })

  it('counts the comics actually in play on a d20 with fewer candidates, not 20', () => {
    const line = renderPool({ pool: poolOf(20), dieSize: 20, eligibleThreadIds: [2, 5, 9] })

    expect(line).toHaveTextContent('3 comics in this roll')
    expect(line).not.toHaveTextContent('20 comics in this roll')
    expect(line).toHaveTextContent('3 of 20 faces in play')
  })

  it('reports zero in play when filters hide every face', () => {
    const line = renderPool({ eligibleThreadIds: [], emptyPoolReason: 'all_filtered_out' })

    expect(line).toHaveTextContent('0 comics in this roll')
    expect(screen.getByText('Every series is filtered out')).toBeInTheDocument()
  })

  it('says the roll is not current instead of a count when it could not refresh', () => {
    const line = renderPool({ poolStatus: 'unavailable', snoozedThreads: snoozed(4) })

    expect(line).toHaveTextContent('Roll not current')
    expect(line).not.toHaveTextContent('in this roll')
    expect(within(line).queryByTestId('roll-status-snoozed-offset')).not.toBeInTheDocument()
  })

  it('keeps the last known count while a refetch recomputes the pool (#7626)', () => {
    const line = renderPool({ pool: [], poolStatus: 'updating', lastKnownPoolCount: 5 })

    expect(line).toHaveTextContent('5 comics in this roll')
    expect(line).toHaveTextContent('Updating…')
    expect(line).not.toHaveTextContent('0 comics')
  })

  it('never renders a loading refetch as an empty pool (#7626)', () => {
    const line = renderPool({ pool: [], poolStatus: 'updating', lastKnownPoolCount: null })

    expect(line).toHaveTextContent('Updating the roll…')
    expect(line).not.toHaveTextContent('0 comics')
    expect(within(line).queryByTestId('roll-status-updating')).not.toBeInTheDocument()
  })

  it('scripts pending to loaded without an intermediate zero (#7626)', () => {
    const { rerender } = render(
      <MemoryRouter>
        <ThreadPool {...baseProps} pool={[]} poolStatus="updating" lastKnownPoolCount={3} />
      </MemoryRouter>,
    )
    // The refetch keeps the last named count; it never paints an empty pool.
    expect(screen.getByTestId('roll-status-line')).toHaveTextContent('3 comics in this roll')
    expect(screen.getByTestId('roll-status-line')).not.toHaveTextContent(/(?:^|\s)0 comics/)

    rerender(
      <MemoryRouter>
        <ThreadPool {...baseProps} pool={poolOf(2)} poolStatus="ready" />
      </MemoryRouter>,
    )
    expect(screen.getByTestId('roll-status-line')).toHaveTextContent('2 comics in this roll')
    expect(screen.queryByTestId('roll-status-updating')).not.toBeInTheDocument()
  })
})
