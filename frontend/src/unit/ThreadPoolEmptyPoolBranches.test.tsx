import { fireEvent, render, screen } from '@testing-library/react'
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom'
import { describe, expect, it, vi } from 'vitest'
import { ThreadPool } from '../pages/RollPage/components/ThreadPool'
import type { RollPoolThread } from '../types/roll'

/** Shows where the pool navigated to and the state it carried. */
function QueueProbe() {
  const location = useLocation()
  return (
    <div data-testid="queue-probe" data-state={JSON.stringify(location.state ?? null)}>
      {location.pathname}
    </div>
  )
}

type PoolProps = Parameters<typeof ThreadPool>[0]

const baseProps: PoolProps = {
  pool: [],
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
}

function expectQueue(state: unknown) {
  const probe = screen.getByTestId('queue-probe')
  expect(probe).toHaveTextContent('/queue')
  expect(JSON.parse(probe.getAttribute('data-state') ?? 'null')).toEqual(state)
}

function mount(overrides: Partial<PoolProps> = {}) {
  return render(
    <MemoryRouter initialEntries={['/roll']}>
      <Routes>
        <Route path="/roll" element={<ThreadPool {...baseProps} {...overrides} />} />
        <Route path="/queue" element={<QueueProbe />} />
      </Routes>
    </MemoryRouter>,
  )
}

describe('ThreadPool empty-pool branch coverage', () => {
  it('navigates to the queue from the blocked branch', () => {
    mount({ pool: [], emptyPoolReason: 'all_blocked' })
    fireEvent.click(screen.getByRole('button', { name: 'Go to Queue' }))
    expectQueue(null)
  })

  it('opens create from the completed branch', () => {
    mount({ pool: [], emptyPoolReason: 'all_completed' })
    fireEvent.click(screen.getByRole('button', { name: '+ Add a Series' }))
    expectQueue({ openCreate: true })
  })

  it('navigates to the queue from the out-of-pool branch', () => {
    mount({ pool: [], emptyPoolReason: 'all_out_of_pool' })
    fireEvent.click(screen.getByRole('button', { name: 'Go to Queue' }))
    expectQueue(null)
  })

  it('opens create and navigates to the queue from the zero-choice branch', () => {
    const zeroChoice: Partial<PoolProps> = {
      pool: [],
      snoozedThreads: [{ id: 2, title: 'Paused' }],
      onResetDice: vi.fn(),
    }
    const first = mount(zeroChoice)
    fireEvent.click(screen.getByRole('button', { name: 'Add Comics' }))
    expectQueue({ openCreate: true })
    first.unmount()

    mount(zeroChoice)
    fireEvent.click(screen.getByRole('button', { name: 'Go to Queue' }))
    expectQueue(null)
  })

  it('reconciles browser snoozes with a no_series reason to show reset', () => {
    const onResetDice = vi.fn()
    mount({
      pool: [],
      emptyPoolReason: 'no_series',
      snoozedThreads: [],
      snoozedCount: 0,
      browserSnoozedThreadIds: [1],
      onResetDice,
    })
    expect(screen.getByText('Every series is snoozed')).toBeInTheDocument()
    expect(screen.getByTestId('reset-dice-zero-choice')).toBeInTheDocument()
    fireEvent.click(screen.getByTestId('reset-dice-zero-choice'))
    expect(onResetDice).toHaveBeenCalledTimes(1)
  })
})
