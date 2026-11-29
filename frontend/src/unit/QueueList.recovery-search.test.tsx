import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { QueueList } from '../pages/QueuePage/QueueList'
import type { ThreadListItem } from '../types'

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

  it('keeps completed/removed matches visible beside active search hits', () => {
    const openCompleted = vi.fn()
    const restoreCompleted = vi.fn()
    // SAFETY: render-only fixture; QueueList reads only id/title from active hit
    // rows, so the omitted ThreadListItem fields are never accessed here.
    const active = { id: 9, title: 'Synthetic Active' } as ThreadListItem
    render(
      <QueueList
        activeThreads={[active]}
        filteredThreads={[active]}
        activeCount={1}
        reorderError={null}
        renderItem={() => <div>Active hit</div>}
        isSearching
        sentinelRef={{ current: null }}
        hasNextPage={false}
        completedMatches={[{ id: 10, title: 'Synthetic Completed', status: 'completed' }]}
        excludedMatches={[{ id: 11, title: 'Synthetic Removed', status: 'excluded' }]}
        onOpenCompletedSeries={openCompleted}
        onRestoreCompletedSeries={restoreCompleted}
      />,
    )

    // The active hit and both inactive matches coexist: search no longer
    // silently drops a completed or removed series just because it has a hit.
    expect(screen.getByTestId('queue-other-matches-inline')).toBeVisible()
    expect(screen.getByTestId('queue-other-matches')).toBeVisible()
    expect(screen.getByTestId('queue-completed-match-10')).toHaveTextContent('Completed')
    expect(screen.getByTestId('queue-excluded-match-11')).toHaveTextContent('Removed')
    fireEvent.click(screen.getByTestId('queue-review-reads-10'))
    fireEvent.click(screen.getByTestId('queue-restore-unread-10'))
    expect(openCompleted).toHaveBeenCalledWith(10)
    expect(restoreCompleted).toHaveBeenCalledWith(10)
  })
})
