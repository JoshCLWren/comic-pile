/**
 * Issue #4445: History items that name an exact owned issue must offer the
 * same shared covered action every other issue surface offers — never a
 * guessed issue, never a thread-only detour. Items without a canonical
 * `issue_id` (legacy/deleted events) render no issue action at all.
 */
import { render, screen, waitFor, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { AxiosAdapter } from 'axios'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import HistoryPage from '../pages/HistoryPage'
import api from '../services/api'
import type { ActivityItem } from '../services/api-activity'
import type { IssueCard } from '../services/issueCardsApi'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'

const ACTIVITY = 'GET /api/v2/activity'
const CARDS = 'POST /api/v2/issues/cards'
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let activityItems: ActivityItem[]
let cardBatches: number[][]

const sagaCard: IssueCard = {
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
  cover_image_url: 'https://comicvine.gamespot.com/a/uploads/original/saga4.jpg',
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
    ...overrides,
  }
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
  activityItems = []
  cardBatches = []
  ledger = installNetworkLedger(api, {
    handlers: {
      [ACTIVITY]: () => ({ data: { items: activityItems, next_page_token: null } }),
      [CARDS]: () => ({ data: { items: [sagaCard] } }),
    },
  })
  // SAFETY: the ledger installs an axios adapter on the client it is given.
  const ledgerAdapter = api.defaults.adapter as AxiosAdapter
  api.defaults.adapter = config => {
    if (config.data) {
      const body: { issue_ids?: number[] } = JSON.parse(String(config.data))
      if (body.issue_ids) cardBatches.push(body.issue_ids)
    }
    return ledgerAdapter(config)
  }
})

afterEach(() => {
  try {
    // Every request the page sent had a route answer (the CSRF prefetch aside).
    expect(ledger.unhandled().filter(route => route !== 'GET /api/v2/auth/csrf')).toEqual([])
  } finally {
    api.defaults.adapter = originalAdapter
  }
})

describe('History exact-issue actions (#4445)', () => {
  it('batches one card projection for visible owned issue ids and renders the shared trigger', async () => {
    activityItems = [
        item({
          event_id: 1050511,
          type: 'roll',
          timestamp: '2026-11-08T15:42:35.028000Z',
          issue_id: 1121330,
          thread_id: 3153,
          thread_title: 'Saga',
          issue_number: '4',
        }),
        item({
          event_id: 1050512,
          type: 'snooze',
          timestamp: '2026-11-08T15:46:25.515000Z',
          thread_id: 3153,
          thread_title: 'Saga',
        }),
    ]

    renderHistory()

    const list = await screen.findByRole('list', { name: 'Activity history' })
    await waitFor(() => expect(cardBatches).toEqual([[1121330]]))
    // Collapsed rows stay compact: no card body mounts until expansion.
    expect(screen.queryByTestId('comic-issue-card')).not.toBeInTheDocument()
    const rows = within(list).getAllByRole('listitem')
    // The snooze row has no canonical issue_id and gets no issue action.
    expect(within(rows[1]).queryByTestId('issue-card-trigger-1121330')).not.toBeInTheDocument()
    expect(within(rows[0]).getByTestId('issue-card-trigger-1121330')).toBeInTheDocument()
  })

  it('opens the shared card with the exact issue, cover and actions on activation', async () => {
    activityItems = [
        item({
          event_id: 1050511,
          type: 'rate',
          timestamp: '2026-11-08T15:42:35.028000Z',
          rating: 4.5,
          issue_id: 1121330,
          thread_id: 3153,
          thread_title: 'Saga',
          issue_number: '4',
        }),
    ]

    renderHistory()

    const trigger = await screen.findByRole('button', { name: 'Reading and ComicVine match actions for Saga #4' })
    await userEvent.click(trigger)
    const card = screen.getByTestId('comic-issue-card')
    expect(card).toHaveAttribute('aria-label', 'Issue Saga #4')
    expect(trigger).toHaveAttribute('aria-expanded', 'true')
    // The compact trigger owns the single cover for its collapsed/expanded
    // surface; the expanded card does not render a duplicate (#8262).
    expect(within(trigger).getByRole('img', { name: 'Cover for Saga #4' })).toHaveAttribute(
      'src',
      'https://comicvine.gamespot.com/a/uploads/scale_small/saga4.jpg',
    )
    expect(screen.queryAllByRole('img', { name: 'Cover for Saga #4' })).toHaveLength(1)
    // The common direct action is present and never routes through Roll.
    expect(within(card).getByRole('button', { name: 'Edit rating' })).toBeEnabled()
    expect(within(card).getByRole('button', { name: 'Mark unread' })).toBeEnabled()
  })
})
