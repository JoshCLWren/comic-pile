import { cleanup, render, screen } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { SeriesPanel } from '../pages/RollPage/components/SeriesPanel'
import type { IssueCard } from '../services/issueCardsApi'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'

let transport: ReadingListTransport
let cardsResponder: (issueIds: number[]) => LedgerResponse

function cardCalls() { return transport.calls('POST /api/v2/issues/cards') }

const unavailableSeries = {
  identity_source: 'unavailable' as const,
  canonical_series_id: null,
  series_name: null,
  average_rating: null,
  ratings_count: 0,
  previous_issue: null,
  recent_ratings: [],
  highest_rating: null,
  lowest_rating: null,
}

const thanosSeries = {
  identity_source: 'comicvine' as const,
  canonical_series_id: '20764',
  series_name: 'Thanos',
  average_rating: 3.71,
  ratings_count: 7,
  previous_issue: { issue_id: 23425, issue_number: '9', rating: 3.5 },
  recent_ratings: [
    { issue_id: 23426, issue_number: '10', rating: 4.0 },
    { issue_id: 23427, issue_number: '11', rating: 3.0 },
  ],
  highest_rating: 4.5,
  lowest_rating: 3.0,
}

beforeEach(() => {
  cardsResponder = () => ({ data: { items: [] } })
  const handlers: HandlerMap = {
    'POST /api/v2/issues/cards': (request) => {
      const body = jsonBody<{ issue_ids: number[] }>(request)
      return cardsResponder(body.issue_ids)
    },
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

describe('SeriesPanel', () => {
  it('renders unavailable state with honest message', () => {
    render(<SeriesPanel series={unavailableSeries} />)
    expect(screen.getByText('Canonical series history unavailable')).toBeInTheDocument()
    expect(screen.getByText('Series history')).toBeInTheDocument()
  })

  it('renders average rating with contributing count', () => {
    render(<SeriesPanel series={thanosSeries} />)
    expect(screen.getByText('3.71')).toBeInTheDocument()
    expect(screen.getByText('7 rated')).toBeInTheDocument()
    expect(screen.getByText('Thanos history')).toBeInTheDocument()
  })

  it('renders previous issue with rating', () => {
    render(<SeriesPanel series={thanosSeries} />)
    expect(screen.getByText('Previous:')).toBeInTheDocument()
    expect(screen.getByText('#9')).toBeInTheDocument()
  })

  it('renders recent ratings', () => {
    render(<SeriesPanel series={thanosSeries} />)
    expect(screen.getByText('Recent ratings')).toBeInTheDocument()
    expect(screen.getByText('#10')).toBeInTheDocument()
    expect(screen.getByText('#11')).toBeInTheDocument()
  })

  it('renders highest and lowest ratings', () => {
    render(<SeriesPanel series={thanosSeries} />)
    expect(screen.getByText('High:')).toBeInTheDocument()
    expect(screen.getByText('4.5')).toBeInTheDocument()
    expect(screen.getByText('Low:')).toBeInTheDocument()
    expect(screen.getByText('3.0')).toBeInTheDocument()
  })

  it('shows no-ratings message when average is null but identity is available', () => {
    const emptySeries = { ...thanosSeries, average_rating: null, ratings_count: 0 }
    render(<SeriesPanel series={emptySeries} />)
    expect(screen.getByText('No ratings yet')).toBeInTheDocument()
  })

  it('renders series name from identity when available', () => {
    const unnamed = { ...thanosSeries, series_name: null }
    render(<SeriesPanel series={unnamed} />)
    expect(screen.getByText('Series history')).toBeInTheDocument()
  })

  it('does not render recent ratings when empty', () => {
    const noRecent = { ...thanosSeries, recent_ratings: [] }
    render(<SeriesPanel series={noRecent} />)
    expect(screen.queryByText('Recent ratings')).not.toBeInTheDocument()
  })

  it('does not render high/low when both are null', () => {
    const noHL = { ...thanosSeries, highest_rating: null, lowest_rating: null }
    render(<SeriesPanel series={noHL} />)
    expect(screen.queryByText('High:')).not.toBeInTheDocument()
    expect(screen.queryByText('Low:')).not.toBeInTheDocument()
  })

  it('does not render previous issue when null', () => {
    const noPrev = { ...thanosSeries, previous_issue: null }
    render(<SeriesPanel series={noPrev} />)
    expect(screen.queryByText('Previous:')).not.toBeInTheDocument()
  })

  it('renders previous issue without rating when null', () => {
    const prevNoRating = {
      ...thanosSeries,
      previous_issue: { issue_id: 23425, issue_number: '9', rating: null },
    }
    render(<SeriesPanel series={prevNoRating} />)
    expect(screen.getByText('#9')).toBeInTheDocument()
  })

  it('has proper aria-labelledby on section', () => {
    render(<SeriesPanel series={thanosSeries} />)
    const section = screen.getByRole('region', { name: /Thanos history/i })
    expect(section).toBeInTheDocument()
  })

  it('has proper aria-labelledby on unavailable section', () => {
    render(<SeriesPanel series={unavailableSeries} />)
    const section = screen.getByRole('region', { name: /Series history/i })
    expect(section).toBeInTheDocument()
  })

  it('renders shared covers for previous and recent issues when card data exists', async () => {
    const cards: IssueCard[] = [
      {
        issue_id: 23425,
        thread_id: 1,
        thread_title: 'Thanos',
        issue_number: '9',
        status: 'read',
        rating: 3.5,
        mapping_state: 'confirmed',
        has_confirmed_identity: true,
        cover_image_url: 'https://cdn.example/thanos-9.jpg',
      },
      {
        issue_id: 23426,
        thread_id: 1,
        thread_title: 'Thanos',
        issue_number: '10',
        status: 'read',
        rating: 4,
        mapping_state: 'confirmed',
        has_confirmed_identity: true,
        cover_image_url: 'https://cdn.example/thanos-10.jpg',
      },
    ]
    cardsResponder = () => ({ data: { items: cards } })

    render(<SeriesPanel series={thanosSeries} />)

    expect(await screen.findByAltText('Cover for Thanos #9')).toHaveAttribute('src', 'https://cdn.example/thanos-9.jpg')
    expect(cardCalls()).toHaveLength(1)
    expect(jsonBody<{ issue_ids: number[] }>(cardCalls()[0]!)).toEqual({ issue_ids: [23425, 23426, 23427] })
    expect(screen.getByAltText('Cover for Thanos #10')).toHaveAttribute('src', 'https://cdn.example/thanos-10.jpg')
  })

  it('exposes the shared covered card entrance for every exact owned issue (#5904)', () => {
    render(<SeriesPanel series={thanosSeries} />)
    for (const id of [23425, 23426, 23427]) {
      expect(screen.getByTestId(`issue-card-trigger-${id}`)).toBeInTheDocument()
    }
    expect(screen.queryByTestId('comic-issue-card')).not.toBeInTheDocument()
  })
})
