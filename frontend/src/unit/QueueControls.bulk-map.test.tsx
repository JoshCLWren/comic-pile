import { render, screen } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { QueueControls } from '../pages/QueuePage/QueueControls'
import type { QueueSortBy } from '../pages/QueuePage/useQueueFilters'

const baseProps = {
  activeCount: 5,
  resultCountText: '5 of 5 series',
  shuffleDisabled: false,
  shufflePending: false,
  onShuffle: vi.fn(),
  onAddSeries: vi.fn(),
  onBulkMapSeries: vi.fn(),
  // SAFETY: test fixture uses the valid default sort option
  sortBy: 'position' as QueueSortBy,
  onSortChange: vi.fn(),
  browseFilter: 'all' as const,
  onBrowseFilterChange: vi.fn(),
  // SAFETY: this fixture applies no tag selection, so the empty list is the
  // unfiltered selection the control accepts.
  tagIds: [] as number[],
  onToggleTag: vi.fn(),
  onClearTags: vi.fn(),
  searchQuery: '',
  onSearchChange: vi.fn(),
}

async function openMore(user: ReturnType<typeof userEvent.setup>) {
  await user.click(screen.getByRole('button', { name: 'More' }))
}

describe('QueueControls bulk mapping entry point', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('renders the ComicVine match action in the More menu', async () => {
    const user = userEvent.setup()
    render(<QueueControls {...baseProps} />)

    expect(screen.queryByRole('menuitem', { name: /match series/i })).not.toBeInTheDocument()
    await openMore(user)

    expect(screen.getByRole('menuitem', { name: /match series to comicvine/i })).toBeInTheDocument()
  })

  it('calls onBulkMapSeries from the More menu', async () => {
    const user = userEvent.setup()
    render(<QueueControls {...baseProps} />)

    await openMore(user)
    await user.click(screen.getByRole('menuitem', { name: /match series to comicvine/i }))

    expect(baseProps.onBulkMapSeries).toHaveBeenCalledTimes(1)
  })

  it('disables the match action when no series need mapping', async () => {
    const user = userEvent.setup()
    render(<QueueControls {...baseProps} bulkMapDisabled />)

    await openMore(user)
    const match = screen.getByRole('menuitem', { name: /match series to comicvine/i })
    expect(match).toHaveAttribute('aria-disabled', 'true')

    await user.click(match)
    expect(baseProps.onBulkMapSeries).not.toHaveBeenCalled()
  })
})
