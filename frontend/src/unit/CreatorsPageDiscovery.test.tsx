import { render, screen, fireEvent, waitFor } from '../test/renderWithQueryClient'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import CreatorsPage from '../pages/CreatorsPage'
import type { CreatorDiscoveryResponse } from '../types/index'
import type { LedgerResponse } from '../test/network-budget/requestLedger'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'

let transport: ReadingListTransport
let discoveriesResponses: Array<LedgerResponse | Promise<LedgerResponse>>

function discoveryCalls(): number {
  return transport.calls('GET /api/v2/creators/discoveries').length
}

function chemistryCalls(): number {
  return transport.calls('GET /api/v2/creators/team-chemistry').length
}

const COMPLETE_COVERAGE = {
  rated_issues_total: 2,
  rated_issues_with_creator_metadata: 2,
  ratings_complete: true,
  read_unrated_issues_total: 0,
  read_unrated_issues_with_creator_metadata: 0,
  read_unrated_complete: true,
  unread_issues_total: 0,
  unread_issues_with_creator_metadata: 0,
  upcoming_complete: true,
}

function makeDiscoveries(): CreatorDiscoveryResponse {
  return {
    views: [
      {
        mode: 'consistently_loved',
        title: 'Most consistently loved',
        description: 'High personal average on a meaningful sample.',
        min_sample: 3,
        total: 1,
        truncated: false,
        max_entries: 10,
        entries: [
          {
            canonical_creator_key: 'creator:100',
            display_name: 'Brian K. Vaughan',
            normalized_roles: ['writer'],
            rated_issue_count: 3,
            average_rating: 5.0,
            median_rating: 5.0,
            rating_stddev: 0.0,
            rating_spread: 0.0,
            min_rating: 5.0,
            max_rating: 5.0,
            top_rating_rate: 1.0,
            top_rating_count: 3,
            unread_issue_count: 0,
            read_unrated_issue_count: 0,
            trend_direction: null,
            earlier_average_rating: null,
            recent_average_rating: null,
            trend_delta: null,
            trend_sample_count: 0,
            reasons: [
              {
                metric: 'average_rating',
                label: 'average rating',
                value: 5.0,
                threshold: 4.0,
                comparison: 'gte',
              },
            ],
          },
        ],
      },
    ],
    coverage: {
      rated_issues_total: 3,
      rated_issues_with_creator_metadata: 3,
      ratings_complete: true,
    },
    minimum_reliable_sample: 3,
    max_entries_per_view: 10,
  }
}

function renderPage() {
  return render(
    <MemoryRouter initialEntries={['/creators']}>
      <Routes>
        <Route path="/creators" element={<CreatorsPage />} />
        <Route path="/creators/:creatorKey" element={<div>Creator detail</div>} />
      </Routes>
    </MemoryRouter>,
  )
}

beforeEach(() => {
  discoveriesResponses = []
  transport = installReadingListTransport({
    'GET /api/v2/creators': () => ({
      data: { items: [], total: 0, limit: 20, offset: 0, coverage: COMPLETE_COVERAGE },
    }),
    'GET /api/v2/creators/discoveries': () =>
      (discoveriesResponses.length > 0
        ? discoveriesResponses.shift()!
        : { data: makeDiscoveries() }),
    'GET /api/v2/creators/team-chemistry': () => ({
      data: {
        pairs: [],
        pairs_total: 0,
        min_shared_team_sample: 3,
        max_ranked_pairs: 10,
        coverage: COMPLETE_COVERAGE,
      },
    }),
  })
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  expect(unhandled).toEqual([])
})

describe('CreatorsPage discovery mode', () => {
  it('keeps the browse directory as the default mode', () => {
    renderPage()

    expect(screen.getByRole('button', { name: 'Browse' })).toHaveAttribute('aria-pressed', 'true')
    expect(screen.getByRole('button', { name: 'Discover' })).toHaveAttribute('aria-pressed', 'false')
    expect(screen.getByLabelText('Search creators by name')).toBeInTheDocument()
    // Discovery stays inert until its mode is visible.
    expect(discoveryCalls()).toBe(0)
    expect(chemistryCalls()).toBe(0)
  })

  it('does not load team chemistry during browsing or searching until explicitly requested', async () => {
    renderPage()
    expect(chemistryCalls()).toBe(0)

    fireEvent.change(screen.getByLabelText('Search creators by name'), {
      target: { value: 'rob' },
    })
    expect(chemistryCalls()).toBe(0)

    fireEvent.click(screen.getByRole('button', { name: 'Show team chemistry' }))
    await waitFor(() => expect(chemistryCalls()).toBe(1))
    expect(screen.getByRole('button', { name: 'Hide team chemistry' })).toHaveAttribute('aria-expanded', 'true')

    fireEvent.click(screen.getByRole('button', { name: 'Hide team chemistry' }))
    expect(chemistryCalls()).toBe(1)
  })

  it('enables the discovery query only once the discover mode is shown', async () => {
    discoveriesResponses.push(new Promise(() => undefined))
    renderPage()

    fireEvent.click(screen.getByRole('button', { name: 'Discover' }))

    await waitFor(() => expect(discoveryCalls()).toBeGreaterThanOrEqual(1))
    expect(screen.queryByLabelText('Search creators by name')).not.toBeInTheDocument()
    expect(screen.getByLabelText('Loading discoveries')).toBeInTheDocument()
  })

  it('renders discovery views and navigates to a creator detail page', async () => {
    renderPage()
    fireEvent.click(screen.getByRole('button', { name: 'Discover' }))

    expect(await screen.findByRole('heading', { name: 'Discover your taste' })).toBeInTheDocument()
    expect(screen.getByText('average rating 5 ≥ 4')).toBeInTheDocument()

    fireEvent.click(screen.getByRole('link', { name: 'Brian K. Vaughan' }))
    expect(screen.getByText('Creator detail')).toBeInTheDocument()
  })

  it('explains a failed discovery load with a recovery action', async () => {
    discoveriesResponses.push({ status: 500, data: { detail: 'boom' } })

    renderPage()
    fireEvent.click(screen.getByRole('button', { name: 'Discover' }))

    expect(await screen.findByRole('alert')).toHaveTextContent('Could not load taste discoveries')
    const callsBeforeRetry = discoveryCalls()
    fireEvent.click(screen.getByRole('button', { name: 'Try again' }))
    await waitFor(() => expect(discoveryCalls()).toBeGreaterThan(callsBeforeRetry))
  })

  it('restores the plain directory when returning to browse', async () => {
    renderPage()
    fireEvent.click(screen.getByRole('button', { name: 'Discover' }))
    expect(await screen.findByRole('heading', { name: 'Discover your taste' })).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Browse' }))

    expect(screen.getByLabelText('Search creators by name')).toBeInTheDocument()
    expect(screen.queryByRole('heading', { name: 'Discover your taste' })).not.toBeInTheDocument()
  })
})
