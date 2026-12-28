import { cleanup, fireEvent, render, screen } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { QueueList } from '../pages/QueuePage/QueueList'
import type { ThreadListItem } from '../types'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'

let transport: ReadingListTransport

const viewport = { mobile: false, tablet: false, desktop: false, wide: false }

function stubMatchMedia() {
  // SAFETY: the stub returns the MediaQueryList members the responsive hooks
  // read (matches/media and listener registration); jsdom has no matchMedia.
  window.matchMedia = ((query: string) => ({
    matches: query.includes('max-width: 767px')
      ? viewport.mobile
      : query.includes('min-width: 768px) and (max-width: 1023px')
        ? viewport.tablet
        : query.includes('min-width: 1280px')
          ? viewport.wide
          : query.includes('min-width: 1024px')
            ? viewport.desktop
            : false,
    media: query,
    onchange: null,
    addListener: vi.fn(),
    removeListener: vi.fn(),
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
    dispatchEvent: vi.fn(() => false),
  })) as typeof window.matchMedia
}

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
  viewport.mobile = false
  viewport.tablet = false
  viewport.desktop = false
  viewport.wide = false
  stubMatchMedia()
  transport = installReadingListTransport({})
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  cleanup()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

describe('QueueList responsive rows', () => {
  it('falls back to one column when no breakpoint matches', () => {
    renderList()
    expect(screen.getByTestId('queue-thread-list')).toBeInTheDocument()
    expect(screen.queryByTestId('queue-gallery-row')).not.toBeInTheDocument()
  })

  it('uses one column on mobile', () => {
    viewport.mobile = true
    renderList()
    expect(screen.getByTestId('queue-thread-list')).toBeInTheDocument()
    expect(screen.queryByTestId('queue-gallery-row')).not.toBeInTheDocument()
  })

  it('keeps one column of wide rows on tablet', () => {
    viewport.tablet = true
    renderList()
    expect(screen.queryByTestId('queue-gallery-row')).not.toBeInTheDocument()
  })

  it('keeps one column of wide rows on a wide desktop', () => {
    viewport.desktop = true
    viewport.wide = true
    renderList()
    expect(screen.queryByTestId('queue-gallery-row')).not.toBeInTheDocument()
  })

  it('keeps one column of wide rows on a narrow desktop', () => {
    viewport.desktop = true
    renderList()
    expect(screen.queryByTestId('queue-gallery-row')).not.toBeInTheDocument()
  })

  it('keeps search results in the same single-column list on a wide desktop', () => {
    viewport.desktop = true
    viewport.wide = true
    renderList({
      isSearching: true,
      filteredThreads: [makeThread(1)],
      renderItem: (thread) => <span>{thread.title}</span>,
    })
    expect(screen.getByTestId('queue-thread-list')).toBeInTheDocument()
    expect(screen.getByText('Series 1')).toBeInTheDocument()
    expect(screen.queryByTestId('queue-gallery-row')).not.toBeInTheDocument()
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

  it('labels an empty blocked filter with a clear message', () => {
    renderList({
      isSearching: true,
      filteredThreads: [],
      browseFilter: 'blocked',
      onClearBrowseFilter: vi.fn(),
    })

    expect(screen.getByText('No active series are blocked.')).toBeVisible()
    expect(screen.getByRole('button', { name: 'Show all comics' })).toBeVisible()
    expect(screen.getByText('No completed or removed series match this filter.')).toBeVisible()
  })

  it('labels an empty ready filter with a clear message', () => {
    renderList({
      isSearching: true,
      filteredThreads: [],
      browseFilter: 'ready',
    })

    expect(screen.getByText('No active series are ready to read.')).toBeVisible()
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
  it('renders copy only when the queue is empty; the header owns the add control', () => {
    renderList({ activeThreads: [], filteredThreads: [] })

    expect(screen.getByTestId('queue-empty')).toBeVisible()
    expect(screen.queryByRole('button', { name: /add series/i })).not.toBeInTheDocument()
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
      renderItem: (thread) => <span>{thread.title}</span>,
    })

    expect(screen.getByTestId('queue-thread-list')).toBeInTheDocument()
    expect(screen.getByText('Series 2')).toBeInTheDocument()
    expect(screen.queryByText('Series 1')).not.toBeInTheDocument()
  })
})
