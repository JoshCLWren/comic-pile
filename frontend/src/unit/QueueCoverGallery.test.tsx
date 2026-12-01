import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router-dom'
import { describe, expect, it, vi } from 'vitest'
import QueueNextHero from '../pages/QueuePage/QueueNextHero'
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

function testWrapper({ children }: { children: React.ReactNode }) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  return (
    <QueryClientProvider client={client}>
      <MemoryRouter>{children}</MemoryRouter>
    </QueryClientProvider>
  )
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

function thread(overrides: Partial<ThreadListItem> = {}): ThreadListItem {
  return cast<ThreadListItem>({
    id: 7,
    title: 'Descender',
    format: 'Comic',
    issues_remaining: 4,
    total_issues: 12,
    next_unread_issue_number: '9',
    queue_position: 1,
    status: 'active',
    series_cover_image_url: 'https://comicvine.gamespot.com/a/uploads/scale_medium/descender.jpg',
    ...overrides,
  })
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
    expect(screen.getByRole('list', { name: 'Series queue' })).toBeInTheDocument()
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

  it('shows the real next issue, position and reading actions in the hero', () => {
    render(<QueueNextHero thread={thread()} activeCount={8} />, { wrapper: testWrapper })

    expect(screen.getByTestId('queue-next-hero')).toBeInTheDocument()
    expect(screen.getByRole('heading', { name: 'Descender' })).toBeInTheDocument()
    expect(screen.getByText('Next issue #9')).toBeInTheDocument()
    expect(screen.getByText('4 issues remaining')).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'Go to Roll' })).toHaveAttribute('href', '/')
    expect(screen.getByRole('link', { name: 'View series' })).toHaveAttribute('href', '/thread/7')
  })

  it('does not fabricate a cover or next issue for an unmapped series', () => {
    render(
      <QueueNextHero
        thread={thread({ series_cover_image_url: null, next_unread_issue_number: null })}
        activeCount={1}
      />,
      { wrapper: testWrapper },
    )

    expect(screen.getByTestId('queue-next-hero-cover-placeholder')).toBeInTheDocument()
    expect(screen.queryByText(/Next issue/)).not.toBeInTheDocument()
  })

  it('renders nothing when the queue has no active series', () => {
    const { container } = render(<QueueNextHero thread={null} activeCount={0} />, {
      wrapper: testWrapper,
    })
    expect(container).toBeEmptyDOMElement()
  })

  it('reads a single remaining issue and falls back to position one', () => {
    render(
      <QueueNextHero thread={thread({ issues_remaining: 1, queue_position: undefined })} activeCount={1} />,
      { wrapper: testWrapper },
    )
    expect(screen.getByText('1 issue remaining')).toBeInTheDocument()
    expect(screen.getByText('Position 1')).toBeInTheDocument()
  })

  it('renders plain anchors when the hero is outside a router', () => {
    render(<QueueNextHero thread={thread()} activeCount={3} />)
    expect(screen.getByRole('link', { name: 'Go to Roll' })).toHaveAttribute('href', '/')
    expect(screen.getByRole('link', { name: 'View series' })).toHaveAttribute('href', '/thread/7')
  })
})
