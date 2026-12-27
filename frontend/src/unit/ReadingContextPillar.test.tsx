import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { MemoryRouter, useLocation } from 'react-router-dom'
import type { ReactNode } from 'react'
import { ReadingContextPillar } from '../pages/RollPage/components/ReadingContextPillar'
import { ToastProvider } from '../contexts/ToastProvider'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'
import type { ReaderContextResponse } from '../types'

let transport: ReadingListTransport

function LocationProbe() {
  const location = useLocation()
  return <div data-testid="location-path">{location.pathname}</div>
}

function PillarProviders({ children }: { children: ReactNode }) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return (
    <QueryClientProvider client={client}>
      <ToastProvider>
        <MemoryRouter>{children}</MemoryRouter>
      </ToastProvider>
    </QueryClientProvider>
  )
}

beforeEach(() => {
  const handlers: HandlerMap = {
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

const ratingThread = {
  id: 7,
  title: 'Animal Man / Swamp Thing',
  issues_remaining: 3,
  queue_position: 1,
  total_issues: null,
  reading_progress: null,
  issue_id: 101,
  issue_number: '2',
  next_issue_id: 102,
  next_issue_number: '3',
  last_rolled_result: null,
}

const baseContext: ReaderContextResponse = {
  issue_id: 101,
  series: {
    identity_source: 'unavailable',
    canonical_series_id: null,
    series_name: null,
    average_rating: null,
    ratings_count: 0,
    previous_issue: null,
    recent_ratings: [],
    highest_rating: null,
    lowest_rating: null,
  },
  crossovers: [],
  local_chain: {
    issues: [
      {
        issue_id: 101,
        issue_number: '2',
        position: 2,
        status: 'unread',
        relation: 'current',
        rating: null,
        crossover_memberships: [],
      },
    ],
    edges: [],
  },
}

function renderPillar(context: ReaderContextResponse, connectedThreads: Parameters<typeof ReadingContextPillar>[0]['connectedThreads'] = []) {
  return render(
    <PillarProviders>
      <LocationProbe />
      <ReadingContextPillar
        activeRatingThread={ratingThread}
        readingOrders={[]}
        connectedThreads={connectedThreads}
        onRefreshThread={vi.fn()}
        readerContext={context}
        isReaderContextLoading={false}
        readerContextError={null}
      />
    </PillarProviders>,
  )
}

describe('ReadingContextPillar dependency and continuity edges', () => {
  it('renders dependency and continuity edges when present', async () => {
    const context: ReaderContextResponse = {
      ...baseContext,
      local_chain: {
        issues: [
          {
            issue_id: 101,
            issue_number: '2',
            position: 2,
            status: 'unread',
            relation: 'current',
            rating: null,
            crossover_memberships: [],
          },
        ],
        edges: [
          {
            id: 11,
            kind: 'dependency',
            source_issue_id: 98,
            target_issue_id: 101,
            source_thread_id: 7,
            target_thread_id: 7,
            source_label: 'Animal Man',
            target_label: 'Swamp Thing',
            note: null,
            explanation: 'Blocked by Animal Man',
          },
        ],
      },
    }

    renderPillar(context)

    await waitFor(() =>
      expect(screen.getByText('Your Reading Order')).toBeInTheDocument(),
    )
    expect(within(screen.getByRole('region', { name: 'Your Reading Order' })).getByText('Blocked by Animal Man')).toBeVisible()
  })

  it('suppresses empty panels when no edges exist', async () => {
    renderPillar(baseContext)

    expect(screen.queryByText('Your Reading Order')).not.toBeInTheDocument()
  })

  it('uses a neutral heading when reading order links run both ways', async () => {
    const context: ReaderContextResponse = {
      ...baseContext,
      local_chain: {
        issues: [
          {
            issue_id: 101,
            issue_number: '2',
            position: 2,
            status: 'unread',
            relation: 'current',
            rating: null,
            crossover_memberships: [],
          },
        ],
        edges: [
          {
            id: 11,
            kind: 'dependency',
            source_issue_id: 98,
            target_issue_id: 101,
            source_thread_id: 7,
            target_thread_id: 1,
            source_label: 'Earlier issue',
            target_label: 'Current issue',
            note: null,
            explanation: null,
          },
          {
            id: 12,
            kind: 'dependency',
            source_issue_id: 101,
            target_issue_id: 102,
            source_thread_id: 1,
            target_thread_id: 8,
            source_label: 'Current issue',
            target_label: 'Later issue',
            note: null,
            explanation: null,
          },
        ],
      },
    }

    renderPillar(context)

    await waitFor(() =>
      expect(screen.getByText('Reading order links:')).toBeInTheDocument(),
    )
    expect(screen.getByText('Earlier issue')).toBeVisible()
    expect(screen.getByText('Later issue')).toBeVisible()
    expect(screen.queryByText('Read first:')).not.toBeInTheDocument()
  })

  it('renders edge endpoint as a span when threadId is null', async () => {
    const context: ReaderContextResponse = {
      ...baseContext,
      local_chain: {
        issues: [
          {
            issue_id: 101,
            issue_number: '2',
            position: 2,
            status: 'unread',
            relation: 'current',
            rating: null,
            crossover_memberships: [],
          },
        ],
        edges: [
          {
            id: 14,
            kind: 'dependency',
            source_issue_id: 101,
            target_issue_id: 99,
            source_thread_id: null,
            target_thread_id: null,
            source_label: 'Orphan A',
            target_label: 'Orphan B',
            note: null,
            explanation: 'No thread',
          },
        ],
      },
    }

    renderPillar(context)

    await waitFor(() =>
      expect(screen.getByText('Your Reading Order')).toBeInTheDocument(),
    )
    const boundaries = within(screen.getByRole('region', { name: 'Your Reading Order' }))
    expect(boundaries.getByText('Orphan A')).toBeVisible()
    expect(boundaries.getByText('Orphan B')).toBeVisible()
    expect(screen.queryByRole('button', { name: 'Open series for Orphan A' })).not.toBeInTheDocument()
  })

  it('falls back to note when explanation is null on an edge', async () => {
    const context: ReaderContextResponse = {
      ...baseContext,
      local_chain: {
        issues: [
          {
            issue_id: 101,
            issue_number: '2',
            position: 2,
            status: 'unread',
            relation: 'current',
            rating: null,
            crossover_memberships: [],
          },
        ],
        edges: [
          {
            id: 15,
            kind: 'dependency',
            source_issue_id: 101,
            target_issue_id: 99,
            source_thread_id: 7,
            target_thread_id: 8,
            source_label: 'A',
            target_label: 'B',
            note: 'fallback note text',
            explanation: null,
          },
        ],
      },
    }

    renderPillar(context)

    await waitFor(() =>
      expect(within(screen.getByRole('region', { name: 'Your Reading Order' })).getByText('fallback note text')).toBeInTheDocument(),
    )
  })
})

describe('ReadingContextPillar roll stats layout', () => {
  const namedContext: ReaderContextResponse = {
    ...baseContext,
    series: {
      ...baseContext.series,
      series_name: 'Justice League Europe',
    },
  }

  it('collapses Roll Result and Series Progress into one column below the mobile breakpoint', () => {
    renderPillar(namedContext)

    const section = screen.getByTestId('roll-stats-section')
    expect(section).toHaveClass('grid-cols-1')
    expect(section).toHaveClass('md:grid-cols-2')
    expect(section).not.toHaveClass('grid-cols-2')
  })

  it('keeps Roll Result above Series Progress in the collapsed mobile column', () => {
    renderPillar(namedContext)

    const section = screen.getByTestId('roll-stats-section')
    const children = Array.from(section.children).map(
      (child) => child.textContent ?? '',
    )
    const rollIndex = children.findIndex((text) => text.includes('Roll Result'))
    const progressIndex = children.findIndex((text) =>
      text.includes('Series Progress'),
    )
    expect(rollIndex).toBeGreaterThanOrEqual(0)
    expect(progressIndex).toBeGreaterThan(rollIndex)
  })
})

describe('ReadingContextPillar loading and error states', () => {
  it('shows a bounded loading card, not the full pillar, when loading with no content', () => {
    const { container } = render(
      <PillarProviders>
        <ReadingContextPillar
          activeRatingThread={ratingThread}
          readingOrders={[]}
          connectedThreads={[]}
          onRefreshThread={vi.fn()}
          readerContext={null}
          isReaderContextLoading={true}
          readerContextError={null}
        />
      </PillarProviders>,
    )
    expect(screen.getByText('Checking reading context…')).toBeInTheDocument()
    expect(screen.queryByText('Reading Context')).not.toBeInTheDocument()
    expect(container.querySelector('.animate-pulse')).not.toBeNull()
  })

  it('renders the full pillar when loading and meaningful content exists', () => {
    render(
      <PillarProviders>
        <ReadingContextPillar
          activeRatingThread={ratingThread}
          readingOrders={[{ id: 1, name: 'Main route', description: null, total_items: 2, completed_items: 1, items: [] }]}
          connectedThreads={[]}
          onRefreshThread={vi.fn()}
          readerContext={null}
          isReaderContextLoading={true}
          readerContextError={null}
        />
      </PillarProviders>,
    )
    expect(screen.getByText('Reading Context')).toBeInTheDocument()
    expect(screen.getByText('Checking reading context…')).toBeInTheDocument()
  })

  it('shows a bounded error card, not the full pillar, when context fails with no content', () => {
    const { container } = render(
      <PillarProviders>
        <ReadingContextPillar
          activeRatingThread={ratingThread}
          readingOrders={[]}
          connectedThreads={[]}
          onRefreshThread={vi.fn()}
          readerContext={null}
          isReaderContextLoading={false}
          readerContextError="Network timeout"
        />
      </PillarProviders>,
    )
    expect(screen.getByText('Local reading context unavailable')).toBeInTheDocument()
    expect(screen.getByText('Network timeout')).toBeInTheDocument()
    expect(screen.queryByText('Reading Context')).not.toBeInTheDocument()
    expect(container.querySelectorAll('.animate-pulse').length).toBe(0)
  })

  it('renders nothing for a successful-empty context', () => {
    const { container } = render(
      <PillarProviders>
        <ReadingContextPillar
          activeRatingThread={ratingThread}
          readingOrders={[]}
          connectedThreads={[]}
          onRefreshThread={vi.fn()}
          readerContext={null}
          isReaderContextLoading={false}
          readerContextError={null}
        />
      </PillarProviders>,
    )
    expect(container.textContent).toBe('')
  })
})

describe('ReadingContextPillar relation label variants', () => {
  it('renders future relation label with series name', async () => {
    const context: ReaderContextResponse = {
      ...baseContext,
      series: {
        ...baseContext.series,
        series_name: 'Amazing Spider-Man',
      },
      local_chain: {
        issues: [
          {
            issue_id: 200,
            issue_number: '10',
            position: 5,
            status: 'unread',
            relation: 'future',
            rating: null,
            crossover_memberships: [],
          },
        ],
        edges: [],
      },
    }

    renderPillar(context)

    const button = await screen.findByRole('button', { name: /Show context for Amazing Spider-Man issue 10/ })
    await userEvent.setup().click(button)

    expect(screen.getByText('Later in Amazing Spider-Man')).toBeVisible()
  })

  it('renders next relation label', async () => {
    const context: ReaderContextResponse = {
      ...baseContext,
      series: {
        ...baseContext.series,
        series_name: 'Saga',
      },
      local_chain: {
        issues: [
          {
            issue_id: 200,
            issue_number: '10',
            position: 5,
            status: 'unread',
            relation: 'next',
            rating: null,
            crossover_memberships: [],
          },
        ],
        edges: [],
      },
    }

    renderPillar(context)

    const button = await screen.findByRole('button', { name: /Show context for Saga issue 10/ })
    await userEvent.setup().click(button)

    expect(screen.getByText('Next up')).toBeVisible()
  })
})

describe('ReadingContextPillar retired crossover memberships', () => {
  it('does not present a legacy crossover link', async () => {
    const context: ReaderContextResponse = {
      ...baseContext,
      series: {
        ...baseContext.series,
        series_name: 'Animal Man',
      },
      local_chain: {
        issues: [
          {
            issue_id: 101,
            issue_number: '2',
            position: 2,
            status: 'read',
            relation: 'previous',
            rating: 4.0,
            crossover_memberships: [{ id: 3, name: 'Annihilation' }],
          },
        ],
        edges: [],
      },
    }

    renderPillar(context)

    const button = await screen.findByRole('button', { name: /Show context for Animal Man issue 2/ })
    await userEvent.setup().click(button)

    expect(screen.queryByRole('button', { name: 'Open Annihilation crossover' })).not.toBeInTheDocument()
    expect(screen.getByTestId('location-path').textContent).toBe('/')
  })
})

it('does not offer legacy crossover authoring even with connected series', () => {
  const connectedThreads: Parameters<typeof ReadingContextPillar>[0]['connectedThreads'] = [
    { thread_id: 9, title: 'Swamp Thing', connection_type: 'dependency', dependency_id: 1, is_circular: false },
  ]
  renderPillar(baseContext, connectedThreads)
  expect(screen.queryByRole('button', { name: /correct continuity/i })).not.toBeInTheDocument()
  expect(screen.queryByText('Continuity Correction')).not.toBeInTheDocument()
})
