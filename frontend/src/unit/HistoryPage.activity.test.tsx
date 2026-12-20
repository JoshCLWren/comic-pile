/**
 * Issue #4822: History must show the actions that actually changed the die.
 *
 * The production defect showed a d6 roll followed by a d8 roll with no
 * intervening snooze, because History read legacy session summaries filtered to
 * session-linked rows. The native `GET /api/v2/activity` resource owns the
 * causal stream now; this test drives the real History page + activity hook
 * against the exact November 8, 2026 sequence (America/Chicago 09:42–10:01)
 * that the reader reported.
 */
import { fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { afterEach, beforeEach, describe, expect, it, vi, type MockInstance } from 'vitest'
import HistoryPage from '../pages/HistoryPage'
import api from '../services/api'
import { activityApi, type ActivityPage } from '../services/api-activity'
import { issueCardsApi } from '../services/issueCardsApi'
import {
  installNetworkLedger,
  type LedgerResponse,
  type NetworkLedger,
} from '../test/network-budget/requestLedger'
import { item, PRODUCTION_SEQUENCE } from './historyActivityFixtures'

vi.spyOn(issueCardsApi, 'fetchCards').mockResolvedValue([])

const ACTIVITY = 'GET /api/v2/activity'
const originalAdapter = api.defaults.adapter
const UNFILTERED = { limit: '50' }

let ledger: NetworkLedger
/**
 * Axios always rejects with an Error, so the two non-Error rejection branches
 * are reached by spying on the real client for that one read.
 */
let listSpy: MockInstance<typeof activityApi.list> | null = null
/** Replies served once each, in order, before `standingReply`. */
let queuedReplies: LedgerResponse[] = []
let standingReply: LedgerResponse = { data: { items: [], next_page_token: null } }

/** Answer every activity read with `page` from now on. */
function serve(page: ActivityPage) {
  standingReply = { data: page }
}

/** Answer the next activity reads with `replies`, one each, then fall back to the standing reply. */
function serveOnce(...replies: LedgerResponse[]) {
  queuedReplies.push(...replies)
}

/** Each activity read the page sent, with its query flattened to one value per key. */
function sentQueries(): Record<string, string>[] {
  return ledger
    .requests()
    .filter((request) => `${request.method} ${request.path}` === ACTIVITY)
    .map((request) =>
      Object.fromEntries(Object.entries(request.query).map(([key, values]) => [key, values.join(',')])),
    )
}

beforeEach(() => {
  queuedReplies = []
  standingReply = { data: { items: [], next_page_token: null } }
  ledger = installNetworkLedger(api, {
    handlers: { [ACTIVITY]: () => queuedReplies.shift() ?? standingReply },
  })
})

afterEach(() => {
  expect(ledger.unhandled().filter((request) => request !== 'GET /api/v2/auth/csrf')).toEqual([])
  api.defaults.adapter = originalAdapter
  listSpy?.mockRestore()
  listSpy = null
})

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

describe('History activity timeline (#4822)', () => {
  it('renders every logical action in causal order, including the snoozes', async () => {
    serve({ items: PRODUCTION_SEQUENCE, next_page_token: null })

    renderHistory()

    const list = await screen.findByRole('list', { name: 'Activity history' })
    const rows = within(list).getAllByRole('listitem')
    expect(rows).toHaveLength(6)
    expect(sentQueries()).toEqual([UNFILTERED])

    expect(rows[0]).toHaveTextContent('Rolled · Saga #4')
    expect(rows[1]).toHaveTextContent('Snoozed · Saga')
    expect(rows[1]).toHaveTextContent('Die d6 → d8')
    expect(rows[2]).toHaveTextContent('Rolled · Paper Girls #7')
    expect(rows[3]).toHaveTextContent('Snoozed · Paper Girls')
    expect(rows[3]).toHaveTextContent('Die d8 → d10')
    expect(rows[4]).toHaveTextContent('Rolled · Astro City: Astra #2')
    expect(rows[5]).toHaveTextContent('Rated 4.5 · Astro City: Astra #2')
    expect(rows[5]).toHaveTextContent('Die d10 → d8')
  })

  it('renders the newest-first stream as issued, so a just-taken action is on top', async () => {
    // The resource now pages `timestamp DESC, id DESC`; the page must preserve
    // that order instead of re-sorting or reversing the first page.
    serve({
      items: [
        item({
          event_id: 30,
          type: 'roll',
          timestamp: '2026-12-20T20:00:00.000000Z',
          die_before: 6,
          thread_id: 10,
          thread_title: 'Saga',
          issue_number: '3',
        }),
        item({
          event_id: 20,
          type: 'rate',
          timestamp: '2026-10-01T12:00:00.000000Z',
          rating: 4.0,
          thread_id: 10,
          thread_title: 'Saga',
          issue_number: '2',
        }),
      ],
      next_page_token: null,
    })

    renderHistory()

    const list = await screen.findByRole('list', { name: 'Activity history' })
    const rows = within(list).getAllByRole('listitem')
    expect(rows[0]).toHaveTextContent('Rolled · Saga #3')
    expect(rows[1]).toHaveTextContent('Rated 4.0 · Saga #2')
  })

  it('shows the rating once and links the owned series to its thread', async () => {
    serve({ items: PRODUCTION_SEQUENCE, next_page_token: null })

    renderHistory()

    const list = await screen.findByRole('list', { name: 'Activity history' })
    expect(within(list).getAllByText('Rated 4.5')).toHaveLength(1)
    expect(within(list).getAllByText('Snoozed')).toHaveLength(2)
    expect(within(list).getAllByText('Rolled')).toHaveLength(3)

    const rows = within(list).getAllByRole('listitem')
    const link = within(rows[5]).getByRole('link', { name: 'Astro City: Astra' })
    expect(link).toHaveAttribute('href', '/thread/8417')
  })

  it('appends the next page when Load more activity is pressed', async () => {
    const user = userEvent.setup()
    serveOnce(
      { data: { items: PRODUCTION_SEQUENCE.slice(0, 5), next_page_token: 'page-2' } },
      {
        data: {
          items: [
          item({
            event_id: 1050517,
            type: 'rate',
            timestamp: '2026-11-08T16:01:54.388000Z',
            die_before: 10,
            die_after: 8,
            rating: 4.5,
            issue_id: 52329,
            thread_id: 8417,
            thread_title: 'Astro City: Astra',
            issue_number: '2',
          }),
          ],
          next_page_token: null,
        },
      },
    )

    renderHistory()

    const list = await screen.findByRole('list', { name: 'Activity history' })
    expect(within(list).getAllByRole('listitem')).toHaveLength(5)

    await user.click(screen.getByRole('button', { name: 'Load more activity' }))

    await waitFor(() => expect(sentQueries()).toHaveLength(2))
    expect(sentQueries()[1]).toEqual({ ...UNFILTERED, page_token: 'page-2' })
    await waitFor(() =>
      expect(within(list).getAllByRole('listitem')).toHaveLength(6),
    )
    expect(within(list).getAllByRole('listitem')[5]).toHaveTextContent('Rated 4.5')
    expect(screen.queryByRole('button', { name: 'Load more activity' })).not.toBeInTheDocument()
  })

  it('offers an in-place Retry when the first page fails', async () => {
    const user = userEvent.setup()
    serveOnce(
      { status: 503, data: { detail: 'network down' } },
      { data: { items: PRODUCTION_SEQUENCE, next_page_token: null } },
    )

    renderHistory()

    expect(await screen.findByRole('alert')).toHaveTextContent('Failed to load activity')

    await user.click(screen.getByRole('button', { name: 'Retry' }))

    await waitFor(() =>
      expect(screen.getByRole('list', { name: 'Activity history' })).toBeInTheDocument(),
    )
    expect(sentQueries()).toEqual([UNFILTERED, UNFILTERED])
  })

  it('says the history is empty rather than showing a fabricated session', async () => {
    serve({ items: [], next_page_token: null })

    renderHistory()

    expect(await screen.findByText('No activity yet')).toBeInTheDocument()
    expect(screen.queryByRole('list', { name: 'Activity history' })).not.toBeInTheDocument()
    expect(screen.queryByText(/session/i)).not.toBeInTheDocument()
  })

  it('names every logical action and renders legacy rows without a fabricated die', async () => {
    const ts = '2026-11-08T15:42:35.028000Z'
    serve({
      items: [
        item({ event_id: 1, type: 'unsnooze', timestamp: ts, die_before: 8, die_after: 10 }),
        item({ event_id: 2, type: 'manual_die', timestamp: ts }),
        item({ event_id: 3, type: 'reset_dice', timestamp: ts }),
        item({ event_id: 4, type: 'manual_die', timestamp: ts, die_after: 20 }),
        item({ event_id: 5, type: 'reset_dice', timestamp: ts, die_after: 6 }),
        item({ event_id: 6, type: 'dismiss', timestamp: ts }),
        item({ event_id: 7, type: 'undo', timestamp: ts }),
        item({ event_id: 8, type: 'rolled_but_skipped', timestamp: ts }),
        item({ event_id: 9, type: 'future_action', timestamp: ts, die_before: 6, die_after: 6 }),
        item({ event_id: 10, type: 'roll', timestamp: ts, thread_id: 42, die_before: 6, issue_number: '3' }),
      ],
      next_page_token: null,
    })

    renderHistory()

    const list = await screen.findByRole('list', { name: 'Activity history' })
    expect(within(list).getAllByRole('listitem')).toHaveLength(10)
    expect(list).toHaveTextContent('Unsnoozed')
    expect(list).toHaveTextContent('Die d8 → d10')
    expect(list).toHaveTextContent('Set die')
    expect(list).toHaveTextContent('Set die to d20')
    expect(list).toHaveTextContent('Reset die')
    expect(list).toHaveTextContent('Reset die to d6')
    expect(list).toHaveTextContent('Die d20')
    expect(list).toHaveTextContent('Die d6')
    expect(list).toHaveTextContent('Dismissed the roll')
    expect(list).toHaveTextContent('Restored')
    expect(list).toHaveTextContent('Skipped')
    expect(list).toHaveTextContent('Future action')
    // A deleted series gets a historical label, never a fabricated link.
    expect(list).toHaveTextContent('Deleted series')
    expect(list).toHaveTextContent('#3')
  })

  it('offers the durable issue_read type and labels it for the reader', async () => {
    const ts = '2026-11-08T16:00:00.000000Z'
    serve({
      items: [item({ event_id: 1, type: 'issue_read', timestamp: ts, issue_number: '1' })],
      next_page_token: null,
    })

    renderHistory()

    const list = await screen.findByRole('list', { name: 'Activity history' })
    expect(within(list).getByRole('listitem')).toHaveTextContent('Marked read')
    // SAFETY: getByRole('option') only matches an <option>, which has a value.
    const option = screen.getByRole('option', { name: 'Marked read' }) as HTMLOptionElement
    expect(option.value).toBe('issue_read')

    await userEvent.selectOptions(
      screen.getByRole('combobox', { name: 'Activity type' }),
      'issue_read',
    )
    await waitFor(() => expect(sentQueries().at(-1)).toEqual({ ...UNFILTERED, type: 'issue_read' }))
  })

  it('shows direct ratings without inventing a die change and renders a subsequent reset', async () => {
    const timestamp = '2026-11-27T15:00:00.000000Z'
    serve({
      items: [
        item({
          event_id: 1,
          type: 'rate',
          timestamp,
          rating: 4.0,
          issue_id: 100,
          thread_id: 10,
          thread_title: 'Saga',
          issue_number: '1',
        }),
        item({
          event_id: 2,
          type: 'reset_dice',
          timestamp,
          die_before: 10,
          die_after: 6,
        }),
      ],
      next_page_token: null,
    })

    renderHistory()

    const list = await screen.findByRole('list', { name: 'Activity history' })
    const rows = within(list).getAllByRole('listitem')
    expect(rows).toHaveLength(2)
    expect(rows[0]).toHaveTextContent('Rated 4.0 · Saga #1')
    expect(rows[0]).not.toHaveTextContent(/Die d\d/i)
    expect(rows[1]).toHaveTextContent('Reset die')
    expect(rows[1]).toHaveTextContent('Die d10 → d6')
  })

  it('normalizes a non-Error failure from the first page', async () => {
    listSpy = vi.spyOn(activityApi, 'list').mockRejectedValueOnce('offline')

    renderHistory()

    expect(await screen.findByRole('alert')).toHaveTextContent('Failed to load activity')
  })

  it('normalizes a non-Error failure from a later page', async () => {
    const user = userEvent.setup()
    serve({ items: PRODUCTION_SEQUENCE.slice(0, 1), next_page_token: 'page-2' })

    renderHistory()

    await screen.findByRole('list', { name: 'Activity history' })
    listSpy = vi.spyOn(activityApi, 'list').mockRejectedValueOnce('offline')
    await user.click(screen.getByRole('button', { name: 'Load more activity' }))

    expect(await screen.findByText('Failed to load more activity')).toBeInTheDocument()
  })

  it('no longer links activity rows to the retired session page (#5886)', async () => {
    serve({
      items: [
        item({
          event_id: 1050511,
          type: 'roll',
          timestamp: '2026-11-08T15:42:35.028000Z',
          die_before: 6,
          issue_id: 1121330,
          thread_id: 3153,
          thread_title: 'Saga',
          issue_number: '4',
        }),
        item({
          event_id: 1050512,
          type: 'snooze',
          timestamp: '2026-11-08T15:46:25.515000Z',
          die_before: 6,
          die_after: 8,
          thread_id: 3153,
          thread_title: 'Saga',
        }),
      ],
      next_page_token: null,
    })

    renderHistory()

    const list = await screen.findByRole('list', { name: 'Activity history' })
    const rows = within(list).getAllByRole('listitem')
    for (const row of rows) {
      expect(within(row).queryByRole('link', { name: 'Session' })).not.toBeInTheDocument()
    }
    expect(list.querySelector('a[href^="/sessions/"]')).toBeNull()
  })

  it('applies combined text, series, type and local-date filters on the server', async () => {
    const user = userEvent.setup()
    serve({ items: PRODUCTION_SEQUENCE, next_page_token: null })

    renderHistory()
    await screen.findByRole('list', { name: 'Activity history' })

    await user.type(screen.getByRole('searchbox', { name: 'Search activity' }), 'Saga')
    await user.type(screen.getByRole('searchbox', { name: 'Series' }), 'Paper Girls')
    await user.selectOptions(screen.getByRole('combobox', { name: 'Activity type' }), 'rate')
    fireEvent.change(screen.getByLabelText('From date'), { target: { value: '2026-11-08' } })
    fireEvent.change(screen.getByLabelText('To date'), { target: { value: '2026-11-09' } })

    await waitFor(
      () =>
        expect(sentQueries().at(-1)).toEqual({
          ...UNFILTERED,
          q: 'Saga',
          series: 'Paper Girls',
          type: 'rate',
          date_from: '2026-11-08',
          date_to: '2026-11-09',
          timezone: Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC',
        }),
    )
  })

  it('clear filters restores the unfiltered chronological stream', async () => {
    const user = userEvent.setup()
    serve({ items: PRODUCTION_SEQUENCE, next_page_token: null })

    renderHistory()
    await screen.findByRole('list', { name: 'Activity history' })
    await user.selectOptions(screen.getByRole('combobox', { name: 'Activity type' }), 'snooze')
    await waitFor(() => expect(sentQueries().at(-1)).toEqual({ ...UNFILTERED, type: 'snooze' }))

    await user.click(screen.getByRole('button', { name: 'Clear filters' }))

    await waitFor(() => expect(sentQueries().at(-1)).toEqual(UNFILTERED))
    expect(screen.getByRole('combobox', { name: 'Activity type' })).toHaveValue('')
  })

  it('never sends an inverted date range and explains the mistake inline', async () => {
    serve({ items: PRODUCTION_SEQUENCE, next_page_token: null })

    renderHistory()
    await screen.findByRole('list', { name: 'Activity history' })
    fireEvent.change(screen.getByLabelText('From date'), { target: { value: '2026-11-09' } })
    fireEvent.change(screen.getByLabelText('To date'), { target: { value: '2026-11-08' } })

    await waitFor(() =>
      expect(screen.getByText('From date must not be after To date.')).toBeInTheDocument(),
    )
    expect(screen.getByLabelText('From date')).toHaveAttribute('aria-invalid', 'true')
    expect(screen.getByLabelText('To date')).toHaveAttribute(
      'aria-describedby',
      'activity-date-range-error',
    )
    const sent = sentQueries()
    expect(sent.length).toBeGreaterThan(0)
    for (const query of sent) {
      expect(
        query.date_from !== undefined && query.date_to !== undefined && query.date_from > query.date_to,
      ).toBe(false)
    }
  })

  it('clear bypasses the text debounce so no half-cleared request is sent', async () => {
    const user = userEvent.setup()
    serve({ items: PRODUCTION_SEQUENCE, next_page_token: null })

    renderHistory()
    await screen.findByRole('list', { name: 'Activity history' })
    await user.type(screen.getByRole('searchbox', { name: 'Search activity' }), 'Saga')
    await waitFor(() => expect(sentQueries().at(-1)).toEqual({ ...UNFILTERED, q: 'Saga' }))
    const beforeClear = sentQueries().length

    await user.click(screen.getByRole('button', { name: 'Clear filters' }))

    await waitFor(() => expect(sentQueries()).toHaveLength(beforeClear + 1))
    expect(sentQueries().at(-1)).toEqual(UNFILTERED)
  })

  it('distinguishes a filtered empty result from an empty history', async () => {
    const user = userEvent.setup()
    serveOnce({ data: { items: PRODUCTION_SEQUENCE, next_page_token: null } })
    serve({ items: [], next_page_token: null })

    renderHistory()
    await screen.findByRole('list', { name: 'Activity history' })
    await user.selectOptions(screen.getByRole('combobox', { name: 'Activity type' }), 'reset_dice')

    expect(await screen.findByText('No activity matches these filters')).toBeInTheDocument()
    expect(screen.queryByText('No activity yet')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Clear filters' })).toBeEnabled()
  })

  it('announces filter results without duplicating the in-flow status role', async () => {
    const user = userEvent.setup()
    serveOnce({ data: { items: PRODUCTION_SEQUENCE, next_page_token: null } })
    serve({ items: [], next_page_token: null })

    renderHistory()
    await screen.findByRole('list', { name: 'Activity history' })
    await user.selectOptions(screen.getByRole('combobox', { name: 'Activity type' }), 'reset_dice')

    const announcement = await screen.findByText('No results for the selected filters')
    expect(announcement).toHaveAttribute('aria-live', 'polite')
    expect(announcement).not.toHaveAttribute('role')
    expect(screen.getAllByRole('status')).toHaveLength(1)
    expect(screen.getByRole('status')).toHaveTextContent('No activity matches these filters')
  })
})
