/**
 * #6107: a background Roll pool refresh is work the app does silently. The
 * committed board stays visible; only a failed refresh earns user-facing copy.
 */
import { fireEvent, render, screen, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router-dom'
import { describe, expect, it, vi } from 'vitest'
import { ThreadPool } from '../pages/RollPage/components/ThreadPool'
import type { RollBootstrapThread } from '../types/rollBootstrap'

type ThreadPoolProps = Parameters<typeof ThreadPool>[0]

const pool: RollBootstrapThread[] = [
  { id: 1, title: 'Series 1', format: 'Comic', issue_id: 100, issue_number: '1' },
  { id: 2, title: 'Series 2', format: 'Comic', issue_id: 200, issue_number: '1' },
]

const baseProps: ThreadPoolProps = {
  pool,
  dieSize: 6,
  isRatingView: false,
  selectedThreadId: null,
  snoozedThreads: [],
  snoozedExpanded: false,
  onThreadClick: vi.fn(),
  onUnsnooze: vi.fn(),
  onToggleSnoozed: vi.fn(),
  onShuffle: vi.fn(),
  unsnoozeIsPending: false,
  shuffleIsPending: false,
  presentation: { dieSlot: <button type="button">Roll die</button> },
}

function renderPool(overrides: Partial<ThreadPoolProps> = {}) {
  return render(
    <MemoryRouter>
      <ThreadPool {...baseProps} {...overrides} />
    </MemoryRouter>,
  )
}

describe('ThreadPool silent pool refresh (#6107)', () => {
  it('keeps the committed faces on screen while reads refresh', () => {
    renderPool({ poolStatus: 'updating' })

    const rollPool = screen.getByLabelText('2 in play, 2 mapped results')
    expect(rollPool).toHaveAttribute('aria-busy', 'true')
    expect(within(rollPool).queryByRole('status')).not.toBeInTheDocument()
    fireEvent.click(screen.getByTestId('roll-candidates-trigger'))
    expect(screen.getAllByRole('button', { name: /die face/i })).toHaveLength(2)
    expect(screen.getByText('2 in play')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Roll die' })).toBeInTheDocument()
  })

  it('keeps the die in place without an empty-state claim when the die changed', () => {
    renderPool({ pool: [], poolStatus: 'updating' })

    const rollPool = screen.getByLabelText('0 in play, 0 mapped results')
    expect(within(rollPool).queryByRole('status')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Roll die' })).toBeInTheDocument()
    expect(screen.queryByText(/nothing to roll yet/i)).not.toBeInTheDocument()
    expect(screen.queryByText(/pool not current/i)).not.toBeInTheDocument()
  })

  it('still reports a failed refresh and offers a retry', () => {
    const onRetryPool = vi.fn()
    renderPool({ pool: [], poolStatus: 'unavailable', onRetryPool })

    expect(screen.getByRole('alert')).toBeInTheDocument()
    const retry = screen.getByRole('button', { name: 'Retry refresh' })
    fireEvent.click(retry)
    expect(onRetryPool).toHaveBeenCalledOnce()
  })
})
