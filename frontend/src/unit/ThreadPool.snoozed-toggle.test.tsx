import { useState } from 'react'
import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { describe, expect, it, vi } from 'vitest'
import { ThreadPool } from '../pages/RollPage/components/ThreadPool'

const snoozedThreads = [
  { id: 11, title: 'Paused One' },
  { id: 12, title: 'Paused Two' },
  { id: 13, title: 'Paused Three' },
  { id: 14, title: 'Paused Four' },
]

/**
 * Stateful harness mirroring the RollPage wiring in
 * `pages/RollPage/index.tsx`: the page owns `snoozedExpanded` and passes
 * `onToggleSnoozed={() => setSnoozedExpanded(!snoozedExpanded)}`.
 * Regression coverage for #6931: clicking the disclosure while expanded
 * must minimize the snoozed comics again.
 */
function SnoozedToggleHarness() {
  const [snoozedExpanded, setSnoozedExpanded] = useState(false)
  return (
    <MemoryRouter>
      <ThreadPool
        pool={[]}
        dieSize={6}
        isRatingView={false}
        selectedThreadId={null}
        snoozedThreads={snoozedThreads}
        snoozedExpanded={snoozedExpanded}
        onThreadClick={vi.fn()}
        onUnsnooze={vi.fn()}
        onToggleSnoozed={() => setSnoozedExpanded(!snoozedExpanded)}
        onShuffle={vi.fn()}
        unsnoozeIsPending={false}
        shuffleIsPending={false}
      />
    </MemoryRouter>
  )
}

describe('ThreadPool snoozed disclosure toggle (#6931)', () => {
  it('expands on first click and minimizes on second click', async () => {
    const user = userEvent.setup()
    render(<SnoozedToggleHarness />)

    const disclosure = screen.getByRole('button', { name: /Snoozed \(4\)/ })
    expect(disclosure).toHaveAttribute('aria-expanded', 'false')
    expect(screen.queryByText('Paused One')).not.toBeInTheDocument()

    await user.click(disclosure)
    expect(disclosure).toHaveAttribute('aria-expanded', 'true')
    expect(screen.getByText('Paused One')).toBeInTheDocument()
    expect(screen.getByText('Paused Four')).toBeInTheDocument()

    await user.click(disclosure)
    expect(disclosure).toHaveAttribute('aria-expanded', 'false')
    expect(screen.queryByText('Paused One')).not.toBeInTheDocument()
    expect(screen.queryByText('Paused Four')).not.toBeInTheDocument()
  })
})
