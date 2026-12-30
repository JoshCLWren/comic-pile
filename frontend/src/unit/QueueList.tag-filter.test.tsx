import { render, screen } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { QueueList } from '../pages/QueuePage/QueueList'

describe('QueueList tag filter empty state (#8277)', () => {
  it('names the tag filter and offers to show all comics', async () => {
    const user = userEvent.setup()
    const onClear = vi.fn()
    render(
      <QueueList
        activeThreads={[]}
        filteredThreads={[]}
        activeCount={8}
        reorderError={null}
        renderItem={() => null}
        isSearching
        tagFilterActive
        onClearBrowseFilter={onClear}
        sentinelRef={{ current: null }}
        hasNextPage={false}
      />,
    )
    expect(screen.getByText('No active series match the selected tags.')).toBeTruthy()
    await user.click(screen.getByRole('button', { name: 'Show all comics' }))
    expect(onClear).toHaveBeenCalledTimes(1)
  })

  it('shows the loading state instead of a false tag no-match', () => {
    render(
      <QueueList
        activeThreads={[]}
        filteredThreads={[]}
        activeCount={8}
        reorderError={null}
        renderItem={() => null}
        isSearching
        tagFilterActive
        sentinelRef={{ current: null }}
        hasNextPage={false}
        isLoading
      />,
    )
    expect(screen.getByTestId('queue-search-loading')).toBeTruthy()
    expect(screen.queryByText('No active series match the selected tags.')).toBeNull()
  })
})
