import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { MemoryRouter } from 'react-router-dom'
import { ThreadPool } from '../pages/RollPage/components/ThreadPool'

const navigate = vi.fn()

vi.mock('react-router-dom', async (importOriginal) => ({
  ...await importOriginal<typeof import('react-router-dom')>(),
  useNavigate: () => navigate,
}))

describe('ThreadPool bootstrap edge branches', () => {
  it('retains keyboard access with a zero selected id and no retired blocked reports', () => {
    const onThreadClick = vi.fn()

    render(
      <MemoryRouter><ThreadPool
        pool={[{ id: 1, title: 'Saga', format: 'Comic' }]}
        isRatingView={false}
        selectedThreadId={0}
        snoozedThreads={[]}
        snoozedExpanded={false}
        onThreadClick={onThreadClick}
        onUnsnooze={vi.fn()}
        onToggleSnoozed={vi.fn()}
        onShuffle={vi.fn()}
        unsnoozeIsPending={false}
        shuffleIsPending={false}
      /></MemoryRouter>,
    )

    fireEvent.click(screen.getByTestId('roll-candidates-trigger'))
    const thread = screen.getByRole('button', { name: /Die face 1: Saga/i })
    expect(thread).not.toHaveClass('pool-thread-selected')
    // Native button semantics own keyboard activation after the div-based
    // cover board was retired (#6045).
    expect(thread.tagName).toBe('BUTTON')
    fireEvent.click(thread)
    expect(onThreadClick).toHaveBeenCalledWith({ id: 1, title: 'Saga', format: 'Comic' })

    expect(screen.queryByRole('link', { name: 'Monstress' })).not.toBeInTheDocument()
    expect(screen.queryByText('Reading requirements are unavailable. Open the series to retry.')).not.toBeInTheDocument()
    expect(screen.queryByText('Read the prerequisite first')).not.toBeInTheDocument()
  })
})
