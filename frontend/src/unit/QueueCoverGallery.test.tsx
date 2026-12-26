import { render, screen } from '../test/renderWithQueryClient'
import { describe, expect, it, vi } from 'vitest'
import { QueueList } from '../pages/QueuePage/QueueList'
import VirtualizedThreadList, {
  type QueueVirtualizer,
  type UseWindowVirtualizerOptions,
} from '../pages/QueuePage/VirtualizedThreadList'
import type { ThreadListItem } from '../types'
import { cast } from '../utils/cast'

interface MockThread {
  id: number
  title: string
}

function mockThreads(count: number): MockThread[] {
  return Array.from({ length: count }, (_, i) => ({ id: i + 1, title: `Series ${i + 1}` }))
}

function virtualizer(rows: number): (options: UseWindowVirtualizerOptions) => QueueVirtualizer {
  return () => ({
    getVirtualItems: () =>
      Array.from({ length: rows }, (_, index) => ({
        key: index,
        index,
        start: index * 440,
        end: (index + 1) * 440,
        size: 440,
        lane: 0,
      })),
    getTotalSize: () => rows * 440,
    measureElement: vi.fn(),
    scrollToIndex: vi.fn(),
  })
}

function queueThreads(
  ...entries: Array<Pick<ThreadListItem, 'id' | 'title'> & { queue_position?: number }>
): ThreadListItem[] {
  return entries.map((entry, index) =>
    cast<ThreadListItem>({
      format: 'Comic',
      issues_remaining: 2,
      status: 'active',
      is_blocked: false,
      blocking_reasons: [],
      created_at: '2024-01-01T00:00:00Z',
      last_activity_at: null,
      manual_creator_credits: [],
      tags: [],
      ...entry,
      queue_position: entry.queue_position ?? index + 1,
    }),
  )
}

function renderQueue({
  activeThreads,
  filteredThreads = activeThreads,
  isSearching = false,
}: {
  activeThreads: ThreadListItem[]
  filteredThreads?: ThreadListItem[]
  isSearching?: boolean
}) {
  const renderedIds: number[] = []
  render(
    <QueueList
      activeThreads={activeThreads}
      filteredThreads={filteredThreads}
      reorderError={null}
      renderItem={(thread, index) => {
        renderedIds.push(thread.id)
        return (
          <div data-testid={`queue-thread-item-${thread.id}`} data-index={index}>
            {thread.title}
          </div>
        )
      }}
      isSearching={isSearching}
      sentinelRef={{ current: null }}
      hasNextPage={false}
      useVirtualizer={virtualizer(filteredThreads.length)}
    />,
  )
  return renderedIds
}

describe('Queue cover-first gallery', () => {
  it('groups threads into bounded responsive rows while keeping windowed rendering', () => {
    const rendered: number[] = []
    render(
      <VirtualizedThreadList
        threads={mockThreads(9)}
        columns={3}
        useVirtualizer={virtualizer(3)}
        renderItem={(_item, index) => {
          rendered.push(index)
          return <div data-testid="gallery-tile">{index + 1}</div>
        }}
      />,
    )

    expect(rendered).toEqual([0, 1, 2, 3, 4, 5, 6, 7, 8])
    expect(screen.getAllByTestId('gallery-tile')).toHaveLength(9)
    const grids = screen.getAllByTestId('queue-gallery-row')
    expect(grids).toHaveLength(3)
    expect(grids[0]).toHaveStyle({ gridTemplateColumns: 'repeat(3, minmax(0, 1fr))' })
  })

  it('preserves the list selectors and infinite-scroll sentinel in gallery mode', () => {
    render(
      <VirtualizedThreadList
        threads={mockThreads(6)}
        columns={2}
        hasNextPage
        sentinelRef={{ current: null }}
        useVirtualizer={virtualizer(3)}
        renderItem={(item) => <div data-testid="gallery-tile">{item.title}</div>}
      />,
    )

    expect(screen.getByTestId('queue-thread-list')).toBeInTheDocument()
    expect(screen.getByRole('list', { name: 'Series in My Comics' })).toBeInTheDocument()
    expect(screen.getByTestId('queue-infinite-scroll-sentinel')).toBeInTheDocument()
  })

  it('keeps the single-column path unchanged when no gallery width is supplied', () => {
    const rendered: number[] = []
    render(
      <VirtualizedThreadList
        threads={mockThreads(9)}
        useVirtualizer={virtualizer(3)}
        renderItem={(_item, index) => {
          rendered.push(index)
          return <div>{index}</div>
        }}
      />,
    )

    expect(rendered).toEqual([0, 1, 2])
  })
})

describe('Queue active gallery rendering', () => {
  it('renders every position-sorted series exactly once, including position #1', () => {
    const threads = queueThreads(
      { id: 1, title: 'First Series', queue_position: 1 },
      { id: 2, title: 'Second Series', queue_position: 2 },
      { id: 3, title: 'Third Series', queue_position: 3 },
    )

    const renderedIds = renderQueue({ activeThreads: threads })

    expect(renderedIds).toEqual([1, 2, 3])
    expect(screen.getAllByTestId(/^queue-thread-item-/)).toHaveLength(3)
    expect(screen.getByText('First Series')).toBeVisible()
    expect(screen.getAllByText('First Series')).toHaveLength(1)
    expect(screen.getAllByText('Second Series')).toHaveLength(1)
    expect(screen.getAllByText('Third Series')).toHaveLength(1)
    expect(screen.getByTestId('queue-thread-item-1')).toHaveAttribute('data-index', '0')
  })

  it('renders a single-series queue exactly once', () => {
    const renderedIds = renderQueue({
      activeThreads: queueThreads({ id: 7, title: 'Only Series', queue_position: 1 }),
    })

    expect(renderedIds).toEqual([7])
    expect(screen.getAllByTestId(/^queue-thread-item-/)).toHaveLength(1)
    expect(screen.getAllByText('Only Series')).toHaveLength(1)
  })

  it('renders the actual sorted result set without adding position #1', () => {
    const threads = queueThreads(
      { id: 1, title: 'Alpha', queue_position: 1 },
      { id: 2, title: 'Beta', queue_position: 2 },
      { id: 3, title: 'Gamma', queue_position: 3 },
    )

    const renderedIds = renderQueue({
      activeThreads: threads,
      // Title sort order differs from saved queue order; the gallery must use
      // the exact result set it is handed instead of resurrecting queue #1.
      filteredThreads: [threads[2], threads[1], threads[0]],
    })

    expect(renderedIds).toEqual([3, 2, 1])
    expect(screen.getAllByTestId(/^queue-thread-item-/)).toHaveLength(3)
    expect(screen.getAllByText('Alpha')).toHaveLength(1)
    expect(screen.getAllByText('Beta')).toHaveLength(1)
    expect(screen.getAllByText('Gamma')).toHaveLength(1)
  })

  it('keeps search results scoped to the filtered matches', () => {
    const threads = queueThreads(
      { id: 1, title: 'Alpha', queue_position: 1 },
      { id: 2, title: 'Beta', queue_position: 2 },
      { id: 3, title: 'Gamma', queue_position: 3 },
    )

    const renderedIds = renderQueue({
      activeThreads: threads,
      filteredThreads: [threads[1]],
      isSearching: true,
    })

    expect(renderedIds).toEqual([2])
    expect(screen.getAllByTestId(/^queue-thread-item-/)).toHaveLength(1)
    expect(screen.getByText('Beta')).toBeVisible()
    expect(screen.queryByText('Alpha')).not.toBeInTheDocument()
    expect(screen.queryByText('Gamma')).not.toBeInTheDocument()
  })

  it('keeps same-title threads distinct by id instead of deduplicating by title', () => {
    const renderedIds = renderQueue({
      activeThreads: queueThreads(
        { id: 42, title: 'Same Title', queue_position: 1 },
        { id: 43, title: 'Same Title', queue_position: 2 },
      ),
    })

    expect(renderedIds).toEqual([42, 43])
    expect(screen.getAllByTestId(/^queue-thread-item-/)).toHaveLength(2)
    expect(screen.getAllByText('Same Title')).toHaveLength(2)
    expect(screen.getByTestId('queue-thread-item-42')).toBeInTheDocument()
    expect(screen.getByTestId('queue-thread-item-43')).toBeInTheDocument()
  })
})
