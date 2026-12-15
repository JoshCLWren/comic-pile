/**
 * Issue #6035: History is a chronological timeline grouped by real dates,
 * with exact owned-issue covers and personal half-point ratings. Legacy events
 * without an owned identity remain visible but never gain a fabricated card.
 */
import { render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router-dom'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import HistoryPage from '../pages/HistoryPage'
import api from '../services/api'
import type { ActivityItem, ActivityPage } from '../services/api-activity'
import { issueCardsApi, type IssueCard } from '../services/issueCardsApi'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'

const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let activityPage: ActivityPage

/** Serve the History activity stream through the real client and transport. */
function serveActivity(page: ActivityPage) {
  activityPage = page
}

const card: IssueCard = {
  issue_id: 1121330,
  thread_id: 3153,
  thread_title: 'Saga',
  issue_number: '4',
  status: 'read',
  rating: 4.5,
  read_at: '2026-11-08T15:00:00Z',
  mapping_state: 'confirmed',
  has_confirmed_identity: true,
  comicvine_issue_id: '4000-4',
  cover_image_url: 'https://comicvine.gamespot.com/a/uploads/scale_small/saga4.jpg',
}

function item(overrides: Partial<ActivityItem> & Pick<ActivityItem, 'event_id' | 'type' | 'timestamp'>): ActivityItem {
  return {
    die_before: null,
    die_after: null,
    rating: null,
    issue_id: null,
    thread_id: null,
    thread_title: null,
    issue_number: null,
    session_id: null,
    ...overrides,
  }
}

const FIRST_DAY = '2026-11-08T15:42:35.028000Z'
const SECOND_DAY = '2026-11-09T15:46:25.515000Z'

function dayLabel(timestamp: string): string {
  return new Intl.DateTimeFormat('en-US', {
    month: 'long',
    day: 'numeric',
    year: 'numeric',
  }).format(new Date(timestamp))
}

function renderHistory() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <HistoryPage />
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

beforeEach(() => {
  activityPage = { items: [], next_page_token: null }
  ledger = installNetworkLedger(api, {
    handlers: { 'GET /api/v2/activity': () => ({ data: activityPage }) },
  })
  vi.spyOn(issueCardsApi, 'fetchCards').mockReset().mockResolvedValue([card])
})

afterEach(() => {
  api.defaults.adapter = originalAdapter
})

function activityRequests() {
  return ledger.requests().filter((request) => request.path === '/api/v2/activity')
}

describe('History date-grouped timeline (#6035)', () => {
  it('groups consecutive events by their real calendar day in resource order', async () => {
    serveActivity({
      items: [
        item({
          event_id: 1,
          type: 'roll',
          timestamp: FIRST_DAY,
          issue_id: 1121330,
          thread_id: 3153,
          thread_title: 'Saga',
          issue_number: '4',
        }),
        item({
          event_id: 2,
          type: 'rate',
          timestamp: SECOND_DAY,
          rating: 4.5,
          issue_id: 1121330,
          thread_id: 3153,
          thread_title: 'Saga',
          issue_number: '4',
        }),
      ],
      next_page_token: null,
    })

    renderHistory()

    const list = await screen.findByRole('list', { name: 'Activity history' })
    expect(list.querySelectorAll('[role="listitem"]')).toHaveLength(2)
    expect(within(list).getByRole('heading', { name: dayLabel(FIRST_DAY) })).toBeInTheDocument()
    expect(within(list).getByRole('heading', { name: dayLabel(SECOND_DAY) })).toBeInTheDocument()
    const rows = within(list).getAllByRole('listitem')
    // The server's causal order is preserved, not re-sorted by timestamp.
    expect(rows[0]).toHaveTextContent('Rolled · Saga #4')
    expect(rows[1]).toHaveTextContent('Rated 4.5 · Saga #4')

    // One bounded batch feeds the covered row; no per-row cover requests.
    await waitFor(() => expect(issueCardsApi.fetchCards).toHaveBeenCalledWith([1121330]))
    expect(within(rows[0]).getByRole('img', { name: 'Cover for Saga #4' })).toHaveAttribute(
      'src',
      'https://comicvine.gamespot.com/a/uploads/scale_small/saga4.jpg',
    )
    expect(within(rows[1]).getByLabelText('Your rating 4.5 out of 5')).toHaveTextContent('4.5 / 5')
    expect(activityRequests()).toHaveLength(1)
    expect(ledger.unhandled()).toEqual([])
  })

  it('keeps legacy events visible without inventing an issue or rating target', async () => {
    serveActivity({
      items: [
        item({
          event_id: 3,
          type: 'roll',
          timestamp: FIRST_DAY,
          thread_title: 'Deleted series',
          issue_number: '3',
        }),
      ],
      next_page_token: null,
    })

    renderHistory()

    const list = await screen.findByRole('list', { name: 'Activity history' })
    expect(list).toHaveTextContent('Deleted series #3')
    expect(within(list).queryByTestId('issue-card-trigger-3')).not.toBeInTheDocument()
    expect(within(list).queryByLabelText(/Your rating/)).not.toBeInTheDocument()
    expect(issueCardsApi.fetchCards).not.toHaveBeenCalled()
    expect(activityRequests()).toHaveLength(1)
    expect(ledger.unhandled()).toEqual([])
  })
})
