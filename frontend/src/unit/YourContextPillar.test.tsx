import { cleanup, render, screen } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { YourContextPillar } from '../pages/RollPage/components/YourContextPillar'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'

let transport: ReadingListTransport

type ThreadOverride = Record<string, string | number | boolean | null>
function ratingThread(overrides: ThreadOverride = {}) {
  return {
    id: 1,
    title: 'Saga',
    issues_remaining: 5,
    total_issues: 10,
    issue_number: '3',
    next_issue_number: '4',
    reading_progress: 'in_progress',
    queue_position: 0,
    issue_id: 100,
    next_issue_id: 101,
    ...overrides,
  }
}

beforeEach(() => {
  const handlers: HandlerMap = {
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  cleanup()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

describe('YourContextPillar reader-context integration', () => {
  it('shows skeleton loading state while fetching', () => {
    const { container } = render(
      <MemoryRouter><YourContextPillar
        activeRatingThread={ratingThread()}
        currentDie={6}
        rating={3.0}
        predictedDie={8}
        onUpdateRating={vi.fn()}
        readerContext={null}
        isLoading={true}
      /></MemoryRouter>,
    )
    const skeletons = container.querySelectorAll('.animate-pulse')
    expect(skeletons.length).toBeGreaterThan(0)
  })

  it('renders series panel with unavailable data', () => {
    render(
      <MemoryRouter><YourContextPillar
        activeRatingThread={ratingThread()}
        currentDie={6}
        rating={3.0}
        predictedDie={8}
        onUpdateRating={vi.fn()}
        readerContext={{
          issue_id: 100,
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
          local_chain: { issues: [], edges: [] },
        }}
        isLoading={false}
      /></MemoryRouter>,
    )
    // The real SeriesPanel surfaces the unavailable state directly.
    expect(screen.getByText('Canonical series history unavailable')).toBeInTheDocument()
  })

  it('renders series panel with populated data', () => {
    render(
      <MemoryRouter><YourContextPillar
        activeRatingThread={ratingThread()}
        currentDie={6}
        rating={3.0}
        predictedDie={8}
        onUpdateRating={vi.fn()}
        readerContext={{
          issue_id: 100,
          series: {
            identity_source: 'comicvine',
            canonical_series_id: '20764',
            series_name: 'Thanos',
            average_rating: 3.71,
            ratings_count: 7,
            previous_issue: null,
            recent_ratings: [],
            highest_rating: null,
            lowest_rating: null,
          },
          crossovers: [],
          local_chain: { issues: [], edges: [] },
        }}
        isLoading={false}
      /></MemoryRouter>,
    )
    expect(screen.getByText('Thanos history')).toBeInTheDocument()
    expect(screen.getByText('7 rated')).toBeInTheDocument()
  })

  it('does not surface retired crossover analytics', () => {
    render(
      <MemoryRouter><YourContextPillar
        activeRatingThread={ratingThread()}
        currentDie={6}
        rating={3.0}
        predictedDie={8}
        onUpdateRating={vi.fn()}
        readerContext={{
          issue_id: 100,
          series: {
            identity_source: 'comicvine',
            canonical_series_id: '20764',
            series_name: 'Thanos',
            average_rating: null,
            ratings_count: 0,
            previous_issue: null,
            recent_ratings: [],
            highest_rating: null,
            lowest_rating: null,
          },
          crossovers: [
            {
              id: 3,
              name: 'Annihilation',
              applies_to_current_issue: true,
              membership_kind: 'issue',
              next_member: null,
              average_rating: 4.0,
              ratings_count: 3,
              read_count: 5,
            },
          ],
          local_chain: { issues: [], edges: [] },
        }}
        isLoading={false}
      /></MemoryRouter>,
    )
    expect(screen.queryByTestId('crossover-analytics')).not.toBeInTheDocument()
    expect(screen.queryByText('Annihilation')).not.toBeInTheDocument()
  })

  it('does not show loading skeleton when loaded', () => {
    const { container } = render(
      <MemoryRouter><YourContextPillar
        activeRatingThread={ratingThread()}
        currentDie={6}
        rating={3.0}
        predictedDie={8}
        onUpdateRating={vi.fn()}
        readerContext={null}
        isLoading={false}
      /></MemoryRouter>,
    )
    expect(container.querySelectorAll('.animate-pulse').length).toBe(0)
  })

  it('does not disable rating slider when context is loading', () => {
    render(
      <MemoryRouter><YourContextPillar
        activeRatingThread={ratingThread()}
        currentDie={6}
        rating={3.0}
        predictedDie={8}
        onUpdateRating={vi.fn()}
        readerContext={null}
        isLoading={true}
      /></MemoryRouter>,
    )
    const slider = screen.getByRole('slider')
    expect(slider).not.toBeDisabled()
  })

  it('does not disable rating slider when context has error', () => {
    render(
      <MemoryRouter><YourContextPillar
        activeRatingThread={ratingThread()}
        currentDie={6}
        rating={3.0}
        predictedDie={8}
        onUpdateRating={vi.fn()}
        readerContext={null}
        isLoading={false}
      /></MemoryRouter>,
    )
    const slider = screen.getByRole('slider')
    expect(slider).not.toBeDisabled()
  })

  it('hides skeleton and panels when not loading and no context', () => {
    render(
      <MemoryRouter><YourContextPillar
        activeRatingThread={ratingThread()}
        currentDie={6}
        rating={3.0}
        predictedDie={8}
        onUpdateRating={vi.fn()}
        readerContext={null}
        isLoading={false}
      /></MemoryRouter>,
    )
    expect(screen.queryByRole('heading', { name: /history/ })).not.toBeInTheDocument()
    expect(screen.queryByTestId('crossover-analytics')).not.toBeInTheDocument()
  })

  it('hides the YOUR CONTEXT chrome when no meaningful context content exists but keeps the rating form', () => {
    render(
      <MemoryRouter><YourContextPillar
        activeRatingThread={ratingThread()}
        currentDie={6}
        rating={3.0}
        predictedDie={8}
        onUpdateRating={vi.fn()}
        readerContext={null}
        isLoading={false}
      /></MemoryRouter>,
    )
    expect(screen.queryByText('Your Context')).not.toBeInTheDocument()
    expect(screen.queryByText('03')).not.toBeInTheDocument()
    expect(screen.getByText('Your rating')).toBeInTheDocument()
    expect(screen.getByText('3.0')).toBeInTheDocument()
  })

  it('keeps the YOUR CONTEXT heading while the reading context loads', () => {
    render(
      <MemoryRouter><YourContextPillar
        activeRatingThread={ratingThread()}
        currentDie={6}
        rating={3.0}
        predictedDie={8}
        onUpdateRating={vi.fn()}
        readerContext={null}
        isLoading={true}
      /></MemoryRouter>,
    )
    expect(screen.getByText('Your Context')).toBeInTheDocument()
    expect(screen.getByText('Your rating')).toBeInTheDocument()
  })

  it('shows last-issue banner when issues_remaining is 1', () => {
    render(
      <MemoryRouter><YourContextPillar
        activeRatingThread={ratingThread({ issues_remaining: 1 })}
        currentDie={6}
        rating={3.0}
        predictedDie={8}
        onUpdateRating={vi.fn()}
        readerContext={null}
        isLoading={false}
      /></MemoryRouter>,
    )
    expect(screen.getByText(/last issue in the series/)).toBeInTheDocument()
  })

  it('shows die consequence info', () => {
    render(
      <MemoryRouter><YourContextPillar
        activeRatingThread={ratingThread()}
        currentDie={6}
        rating={4.0}
        predictedDie={4}
        onUpdateRating={vi.fn()}
        readerContext={null}
        isLoading={false}
      /></MemoryRouter>,
    )
    expect(screen.getByText('d6 → d4')).toBeInTheDocument()
    expect(screen.queryByText('More focused next roll')).not.toBeInTheDocument()
  })
})
