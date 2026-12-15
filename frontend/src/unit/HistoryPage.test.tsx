/**
 * History page regressions that are independent of the exact activity payload.
 *
 * The session-summary assertions that used to live here were retired with the
 * #4822 cutover: History now renders the owner-scoped `GET /api/v2/activity`
 * stream. The causal Nov 8 sequence itself is covered by
 * `HistoryPage.activity.test.tsx`; this file keeps the still-applicable empty,
 * bounded-loading and recovery contracts (#3572, #3429) pointed at the real
 * page and service rather than a stale session mock.
 */
import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { AxiosAdapter } from 'axios'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import HistoryPage from '../pages/HistoryPage'
import api from '../services/api'
import type { ActivityItem } from '../services/api-activity'
import {
  installNetworkLedger,
  type LedgerResponse,
  type NetworkLedger,
  type QueryValues,
} from '../test/network-budget/requestLedger'

const ACTIVITY = 'GET /api/v2/activity'
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
/** Answers for successive activity reads; the last one repeats. `pending` never settles. */
let answers: Array<LedgerResponse | 'pending'>
let current: LedgerResponse | undefined
/** Query of every activity read the page sent, settled or not. */
let activityReads: QueryValues[]

function answer(...responses: Array<LedgerResponse | 'pending'>) {
  answers = responses
}

function page(items: ActivityItem[], nextPageToken: string | null = null): LedgerResponse {
  return { data: { items, next_page_token: nextPageToken } }
}

const failure: LedgerResponse = { status: 503, data: { detail: 'network down' } }

const rolled: ActivityItem = {
  event_id: 9001,
  type: 'roll',
  timestamp: '2026-11-08T15:42:35.028000Z',
  die_before: 6,
  die_after: null,
  rating: null,
  issue_id: 1121330,
  thread_id: 3153,
  thread_title: 'Saga',
  issue_number: '4',
  session_id: null,
}

const snoozed: ActivityItem = {
  event_id: 9002,
  type: 'snooze',
  timestamp: '2026-11-08T15:46:25.515000Z',
  die_before: 6,
  die_after: 8,
  rating: null,
  issue_id: null,
  thread_id: 3153,
  thread_title: 'Saga',
  issue_number: null,
  session_id: null,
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

function expectNoExportSummary() {
  expect(screen.queryByRole('link', { name: /export summary/i })).not.toBeInTheDocument()
  expect(screen.queryByRole('button', { name: /export summary/i })).not.toBeInTheDocument()
  expect(screen.queryByText(/export summary/i)).not.toBeInTheDocument()

  const hrefs = Array.from(document.querySelectorAll('a')).map((a) => a.getAttribute('href'))
  expect(hrefs).not.toContain('/admin/export/summary/')
  expect(hrefs).not.toContain('/api/admin/export/summary/')
  expect(hrefs.filter((href) => (href ?? '').includes('/export/'))).toEqual([])
}

beforeEach(() => {
  answers = []
  current = undefined
  activityReads = []
  ledger = installNetworkLedger(api, {
    handlers: {
      [ACTIVITY]: () => current,
      'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
    },
  })
  // SAFETY: the ledger installs an axios adapter on the client it is given.
  const ledgerAdapter = api.defaults.adapter as AxiosAdapter
  api.defaults.adapter = config => {
    if (!String(config.url).endsWith('/v2/activity')) return ledgerAdapter(config)
    const params = new URLSearchParams()
    Object.entries(config.params ?? {}).forEach(([key, value]) => params.append(key, String(value)))
    const query: QueryValues = {}
    params.forEach((value, key) => { query[key] = [...(query[key] ?? []), value] })
    activityReads.push(query)
    const next = answers.length > 1 ? answers.shift() : answers[0]
    if (next === 'pending') return new Promise(() => undefined)
    current = next
    return ledgerAdapter(config)
  }
})

afterEach(() => {
  expect(ledger.unhandled().filter(route => route !== 'GET /api/v2/auth/csrf')).toEqual([])
  api.defaults.adapter = originalAdapter
})

describe('History page contracts', () => {
  it('renders the empty activity state without an Export Summary control (issue #3572)', async () => {
    answer(page([]))

    renderHistory()

    expect(await screen.findByText('No activity yet')).toBeInTheDocument()
    expect(screen.getByRole('heading', { name: 'History' })).toBeInTheDocument()
    expect(screen.getByText('Your reading activity')).toBeInTheDocument()
    expectNoExportSummary()
  })

  it('renders the activity list without an Export Summary control (issue #3572)', async () => {
    answer(page([rolled, snoozed]))

    renderHistory()

    const list = await screen.findByRole('list', { name: 'Activity history' })
    expect(list).toBeInTheDocument()
    expect(list.querySelectorAll('[role="listitem"]')).toHaveLength(2)
    // Scope the exact assertion to the list: the type <select> also has a
    // "Snoozed" option, so a whole-document text check would be weaker.
    expect(within(list).getByText('Snoozed')).toBeInTheDocument()
    expectNoExportSummary()
  })

  it('holds a bare spinner before any initial attempt has failed (issue #3429)', () => {
    answer('pending')

    renderHistory()

    expect(screen.getByText('Loading...', { exact: true })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Retry' })).not.toBeInTheDocument()
    expect(screen.queryByText(/still loading/i)).not.toBeInTheDocument()
  })

  it('keeps bounded recovery copy visible while the first page retries (issue #3429)', async () => {
    const user = userEvent.setup()
    answer(failure, 'pending')

    renderHistory()

    expect(await screen.findByText('Failed to load activity')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Retry' }))

    await waitFor(() => expect(activityReads).toHaveLength(2))
    expect(
      await screen.findByText('Still loading your history… your library is safe.'),
    ).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Retry' }))
    expect(screen.getByRole('button', { name: 'Retry' })).toBeInTheDocument()
    expect(screen.queryByText('Loading...', { exact: true })).not.toBeInTheDocument()
  })

  it('offers an in-place retry when a later activity page fails', async () => {
    const user = userEvent.setup()
    answer(page([rolled], 'page-2'), failure, page([snoozed]))

    renderHistory()

    await screen.findByRole('list', { name: 'Activity history' })
    await user.click(screen.getByRole('button', { name: 'Load more activity' }))

    expect(await screen.findByText('Failed to load more activity')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Retry' }))

    await waitFor(() => expect(activityReads).toHaveLength(3))
    await waitFor(() =>
      expect(
        screen.getByRole('list', { name: 'Activity history' }).querySelectorAll('[role="listitem"]'),
      ).toHaveLength(2),
    )
    // The retry asks for the same continuation page with no filters set.
    expect(activityReads.at(-1)).toEqual({ ...activityReads[0], page_token: ['page-2'] })
    expect(Object.keys(activityReads[0] ?? {})).toEqual(['limit'])
  })

  it('shows a bounded indicator while a later activity page is loading', async () => {
    const user = userEvent.setup()
    answer(page([rolled], 'page-2'), 'pending')

    renderHistory()

    await screen.findByRole('list', { name: 'Activity history' })
    await user.click(screen.getByRole('button', { name: 'Load more activity' }))

    expect(await screen.findByText('Loading more...')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Load more activity' })).not.toBeInTheDocument()
  })
})
