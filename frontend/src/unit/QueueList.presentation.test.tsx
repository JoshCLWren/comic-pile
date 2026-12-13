import { fireEvent, render, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { QueueList } from '../pages/QueuePage/QueueList'
import type { ThreadListItem } from '../types'

const responsive = { isMobile: false, isTablet: false, isDesktop: false }
let wide = false

vi.mock('../utils/responsive', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../utils/responsive')>()
  return {
    ...actual,
    useResponsive: () => responsive,
    useMatchMedia: () => wide,
  }
})

vi.mock('../pages/QueuePage/VirtualizedThreadList', () => ({
  default: ({ threads, columns }: { threads: unknown[]; columns: number }) => (
    <div data-testid="virtual-list" data-columns={columns} data-count={threads.length} />
  ),
}))

function makeThread(id: number): ThreadListItem {
  // SAFETY: the presentation states under test read only the identity fields;
  // every other ThreadListItem field is irrelevant to these renders.
  return { id, title: `Series ${id}` } as ThreadListItem
}

type QueueListProps = Parameters<typeof QueueList>[0]

function renderList(overrides: Partial<QueueListProps> = {}) {
  return render(
    <QueueList
      activeThreads={[makeThread(1)]}
      filteredThreads={[makeThread(1)]}
      reorderError={null}
      renderItem={() => null}
      isSearching={false}
      sentinelRef={{ current: null }}
      hasNextPage={false}
      {...overrides}
    />,
  )
}

beforeEach(() => {
  responsive.isMobile = false
  responsive.isTablet = false
  responsive.isDesktop = false
  wide = false
})

describe('QueueList responsive columns', () => {
  it('falls back to one column when no breakpoint matches', () => {
    renderList()
    expect(screen.getByTestId('virtual-list')).toHaveAttribute('data-columns', '1')
  })

  it('uses one column on mobile', () => {
    responsive.isMobile = true
    renderList()
    expect(screen.getByTestId('virtual-list')).toHaveAttribute('data-columns', '1')
  })

  it('uses two columns on tablet', () => {
    responsive.isTablet = true
    renderList()
    expect(screen.getByTestId('virtual-list')).toHaveAttribute('data-columns', '2')
  })

  it('uses four columns on a wide desktop', () => {
    responsive.isDesktop = true
    wide = true
    renderList()
    expect(screen.getByTestId('virtual-list')).toHaveAttribute('data-columns', '4')
  })

  it('uses three columns on a narrow desktop', () => {
    responsive.isDesktop = true
    renderList()
    expect(screen.getByTestId('virtual-list')).toHaveAttribute('data-columns', '3')
  })
})

describe('QueueList search states', () => {
  it('shows the pending loader while a filtered page is still loading', () => {
    renderList({
      isSearching: true,
      filteredThreads: [],
      activeCount: 2,
      isLoading: true,
    })

    expect(screen.getByTestId('queue-search-loading')).toBeVisible()
  })

  it('labels an unmapped search and clears the browse filter', () => {
    const onClearBrowseFilter = vi.fn()
    renderList({
      isSearching: true,
      filteredThreads: [],
      browseFilter: 'unmapped',
      onClearBrowseFilter,
      completedMatches: [{ id: 10, title: 'Done Saga', status: 'completed' }],
    })

    expect(screen.getByText('No active series have unmapped comics.')).toBeVisible()
    expect(screen.getByText('Completed or removed series with unmapped comics:')).toBeVisible()
    fireEvent.click(screen.getByRole('button', { name: 'Show all comics' }))
    expect(onClearBrowseFilter).toHaveBeenCalledTimes(1)
  })

  it('labels a missing-cover search and lists only removed matches', () => {
    renderList({
      isSearching: true,
      filteredThreads: [],
      browseFilter: 'missing_cover',
      excludedMatches: [{ id: 11, title: 'Removed Saga', status: 'excluded' }],
      onOpenExcludedSeries: vi.fn(),
    })

    expect(screen.getByText('No active series have comics missing a cover.')).toBeVisible()
    expect(screen.getByText('Completed or removed series with comics missing a cover:')).toBeVisible()
    expect(screen.getByText('Removed Saga')).toBeVisible()
  })

  it('labels an upcoming-releases search without inventing removed matches', () => {
    renderList({
      isSearching: true,
      filteredThreads: [],
      browseFilter: 'upcoming',
    })

    expect(screen.getByText('No active series have upcoming releases.')).toBeVisible()
    expect(screen.getByText('No completed or removed series match this filter.')).toBeVisible()
  })

  it('reports when neither the active nor the other collections match a search', () => {
    renderList({ isSearching: true, filteredThreads: [] })

    expect(screen.getByText('No active series match your search.')).toBeVisible()
    expect(screen.getByText('No completed or removed series match this search either.')).toBeVisible()
  })

  it('reports when only the other collections fail a browse-filtered search', () => {
    renderList({
      isSearching: true,
      filteredThreads: [],
      browseFilter: 'missing_cover',
    })

    expect(screen.getByText('No completed or removed series match this filter.')).toBeVisible()
  })
})

describe('QueueList empty and error states', () => {
  it('offers the create flow when the queue is empty', () => {
    const onAddSeries = vi.fn()
    renderList({ activeThreads: [], filteredThreads: [], onAddSeries })

    fireEvent.click(screen.getByTestId('queue-empty-add-series'))
    expect(onAddSeries).toHaveBeenCalledTimes(1)
  })

  it('renders copy only when the empty queue has no create handler', () => {
    renderList({ activeThreads: [], filteredThreads: [] })

    expect(screen.getByTestId('queue-empty')).toBeVisible()
    expect(screen.queryByTestId('queue-empty-add-series')).not.toBeInTheDocument()
  })

  it('surfaces a reorder error above the list', () => {
    renderList({ reorderError: 'Could not reorder' })

    expect(screen.getByTestId('queue-reorder-error')).toHaveTextContent('Could not reorder')
  })

  it('renders the filtered rows in the virtualized list', () => {
    renderList({
      activeThreads: [makeThread(1), makeThread(2)],
      filteredThreads: [makeThread(2)],
      hasNextPage: true,
    })

    expect(screen.getByTestId('virtual-list')).toHaveAttribute('data-count', '1')
  })
})
