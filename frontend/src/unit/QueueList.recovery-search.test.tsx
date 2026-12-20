import { fireEvent, render, screen } from '../test/renderWithQueryClient'
import { describe, expect, it, vi } from 'vitest'
import { QueueList } from '../pages/QueuePage/QueueList'

describe('#4657 Queue completed/removed search recovery', () => {
  it('labels completed and removed matches and exposes their existing recovery actions', () => {
    const openCompleted = vi.fn()
    const restoreCompleted = vi.fn()
    const openExcluded = vi.fn()
    render(
      <QueueList
        activeThreads={[]}
        filteredThreads={[]}
        reorderError={null}
        renderItem={() => null}
        isSearching
        sentinelRef={{ current: null }}
        hasNextPage={false}
        completedMatches={[{ id: 10, title: 'Synthetic Completed', status: 'completed' }]}
        excludedMatches={[{ id: 11, title: 'Synthetic Removed', status: 'excluded' }]}
        onOpenCompletedSeries={openCompleted}
        onRestoreCompletedSeries={restoreCompleted}
        onOpenExcludedSeries={openExcluded}
      />,
    )

    expect(screen.getByText('Synthetic Completed')).toBeVisible()
    expect(screen.getByText('Completed')).toBeVisible()
    expect(screen.getByText('Synthetic Removed')).toBeVisible()
    expect(screen.getByText('Removed')).toBeVisible()

    fireEvent.click(screen.getByRole('button', { name: 'Review reads' }))
    fireEvent.click(screen.getByRole('button', { name: 'Restore unread' }))
    fireEvent.click(screen.getByRole('button', { name: 'Open removed' }))
    expect(openCompleted).toHaveBeenCalledWith(10)
    expect(restoreCompleted).toHaveBeenCalledWith(10)
    expect(openExcluded).toHaveBeenCalledWith(11)
  })
})
