/**
 * Issue #5694: Reader Stats must render truthful, owner-scoped aggregates with
 * a non-color-only calendar, accurate read/issue labels and honest empty,
 * loading and error states.
 */
import { render, screen, waitFor, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import ReaderStatsPage from '../pages/ReaderStatsPage'
import api from '../services/api'
import { AuthContext, type AuthContextValue } from '../contexts/AuthContext'
import { AmbientWallProvider } from '../contexts/AmbientWallContext'
import type { ReaderStats } from '../services/api-reader-stats'
import {
  installNetworkLedger,
  type LedgerResponse,
  type NetworkLedger,
} from '../test/network-budget/requestLedger'

const STATS = 'GET /api/v2/readerStats'
const user = { id: 42, username: 'reader', is_admin: false }
const auth: AuthContextValue = {
  user, isAuthenticated: true, isLoading: false,
  authState: { status: 'authenticated', user, isLoading: false, error: null, retryCount: 0, lastRetryAt: null },
  login: async () => undefined, logout: () => undefined, revalidateSession: async () => undefined,
  recoverSession: async () => undefined, retryAuth: async () => undefined, clearAuthError: () => undefined,
}
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let artwork: LedgerResponse
/** Answers for successive stats reads; the last one repeats. */
let answers: LedgerResponse[]

function answer(...responses: LedgerResponse[]) {
  answers = responses
}

function statsReads() {
  return ledger.requests().filter(request => `${request.method} ${request.path}` === STATS)
}

function stats(overrides: Partial<ReaderStats> = {}): ReaderStats {
  return {
    from: '2026-11-24',
    to: '2026-11-29',
    timezone: 'America/Chicago',
    has_any_history: true,
    current_streak: 3,
    longest_streak: 4,
    today_read: false,
    total_reads: 7,
    distinct_issues: 5,
    calendar: Array.from({ length: 6 }, (_, index) => ({
      date: `2026-11-${24 + index}`,
      weekday: ['Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'][index] ?? 'Mon',
      reads: index === 5 ? 0 : index === 4 ? 3 : 1,
    })),
    top_series: [
      { thread_id: 42, title: 'Saga', read_count: 4, distinct_issues: 3 },
    ],
    rated_issues: 3,
    average_rating: 7.5,
    coverage_note: null,
    ...overrides,
  }
}

function renderPage() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        {/* The wall is shell-owned now; wrap the page like the real app does
            so its pause control still has a wall to drive (#7799). */}
        <AmbientWallProvider ownerId={user.id}>
          <AuthContext.Provider value={auth}><ReaderStatsPage /></AuthContext.Provider>
        </AmbientWallProvider>
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

beforeEach(() => {
  answers = []
  artwork = { data: { items: [], next_page_token: null } }
  ledger = installNetworkLedger(api, {
    handlers: {
      [STATS]: () => (answers.length > 1 ? answers.shift() : answers[0]),
      'GET /api/v2/ambientCovers': () => artwork,
    },
  })
})

afterEach(() => {
  vi.unstubAllGlobals()
  expect(ledger.unhandled()).toEqual([])
  api.defaults.adapter = originalAdapter
})

describe('ReaderStatsPage (#5694)', () => {
  it('shows streaks, separated read/issue totals and an accessible calendar', async () => {
    answer({ data: stats() })

    renderPage()

    expect(await screen.findByText('Completed reads')).toBeDefined()
    expect(screen.getByText('7')).toBeDefined()
    expect(screen.getByText('5')).toBeDefined()
    expect(screen.getByText('3 days')).toBeDefined()
    expect(screen.getByText('No read today yet — yesterday still counts')).toBeDefined()

    const calendar = screen.getByTestId('reader-stats-calendar')
    const cell = within(calendar).getByTestId('reader-stats-day-2026-11-28')
    expect(cell.getAttribute('aria-label')).toBe('2026-11-28: 3 completed reads')

    // Counts are present as text and in a real table, not only as color.
    const table = screen.getByRole('table', { name: 'Completed reads for each reader-local day in the selected range' })
    expect(within(table).getAllByRole('row')).toHaveLength(7) // header + six days
    expect(within(table).getByText('2026-11-29')).toBeDefined()

    const series = screen.getByRole('link', { name: 'Saga' })
    expect(series.getAttribute('href')).toBe('/thread/42')
    expect(screen.getByText('7.5')).toBeDefined()
    expect(screen.getByRole('link', { name: 'Back to History' }).getAttribute('href')).toBe('/history')
  })

  it('lets the reader pause art without requesting creator scenes or changing the selected range', async () => {
    answer({ data: stats() })
    renderPage()
    await screen.findByText('Completed reads')
    expect(screen.queryByTestId('creator-showcase-strip')).toBeNull()
    const pause = screen.getByRole('button', { name: 'Pause background art' })
    await userEvent.click(pause)
    expect(pause).toHaveAttribute('aria-pressed', 'true')
    expect(screen.getByRole('button', { name: '30 days' })).toHaveAttribute('aria-pressed', 'true')
    await userEvent.click(pause)
    expect(pause).toHaveAttribute('aria-pressed', 'false')
    expect(statsReads()).toHaveLength(1)
  })

  it.each([200, 503])('keeps stats usable when the cover pool is empty or unavailable (%i)', async status => {
    vi.stubGlobal('ResizeObserver', class {
      private notify: (entries: { contentRect: DOMRect }[]) => void
      constructor(notify: (entries: { contentRect: DOMRect }[]) => void) { this.notify = notify }
      observe() { this.notify([{ contentRect: new DOMRect(0, 0, 390, 844) }]) }
      disconnect() {}
    })
    if (status !== 200) artwork = { status, data: { detail: 'unavailable' } }
    answer({ data: stats() })
    renderPage()
    await screen.findByText('Reading calendar')
    await waitFor(() => expect(ledger.requests().filter(r => r.path === '/api/v2/ambientCovers')).toHaveLength(1))
    await userEvent.click(screen.getByRole('button', { name: '7 days' }))
    await waitFor(() => expect(statsReads()).toHaveLength(2))
    expect(await screen.findByTestId('ambient-cover-canvas')).toHaveAttribute('data-state', 'empty')
    expect(await screen.findByText('Completed reads')).toBeVisible()
    expect(screen.queryByRole('alert')).toBeNull()
  })

  it('reports an empty period without treating it as a load failure', async () => {
    answer({ data: stats({
      total_reads: 0,
      distinct_issues: 0,
      calendar: stats().calendar.map((day) => ({ ...day, reads: 0 })),
      top_series: [],
      rated_issues: 0,
      average_rating: null,
    }) })

    renderPage()

    expect(await screen.findByText('No recorded reads in this period')).toBeDefined()
    expect(screen.queryByRole('alert')).toBeNull()
    // An empty period omits the zero-value dashboard instead of showing a wall of cards.
    expect(screen.queryByText('Current streak')).toBeNull()
    expect(screen.queryByText('Reading calendar')).toBeNull()
    expect(screen.queryByTestId('reader-stats-calendar')).toBeNull()
  })

  it('distinguishes a reader with no History from an empty period', async () => {
    answer({ data: stats({
      has_any_history: false,
      total_reads: 0,
      distinct_issues: 0,
      calendar: stats().calendar.map((day) => ({ ...day, reads: 0 })),
      top_series: [],
      rated_issues: 0,
      average_rating: null,
    }) })

    renderPage()

    expect(await screen.findByText('No recorded history yet')).toBeDefined()
    expect(screen.queryByText('No recorded reads in this period')).toBeNull()
    expect(screen.queryByRole('alert')).toBeNull()
    expect(screen.queryByTestId('reader-stats-calendar')).toBeNull()
  })

  it('keeps a failed load distinct from an empty period and recovers on Retry', async () => {
    answer(
      { status: 503, data: { detail: 'network down' } },
      { data: stats({ total_reads: 1, calendar: stats().calendar.slice(0, 1) }) },
    )

    renderPage()

    expect(await screen.findByRole('alert')).toHaveTextContent('Failed to load reading stats')
    await userEvent.click(screen.getByRole('button', { name: 'Retry' }))
    await waitFor(() => expect(screen.queryByRole('alert')).toBeNull())
    expect(await screen.findByText('Completed reads')).toBeDefined()
    expect(statsReads()).toHaveLength(2)
  })

  it('requests a bounded range when the reader changes the date range', async () => {
    answer({ data: stats() })

    renderPage()
    await screen.findByText('Completed reads')

    await userEvent.click(screen.getByRole('button', { name: '7 days' }))
    await waitFor(() => expect(statsReads().at(-1)?.query.days).toEqual(['7']))
    expect(screen.getByRole('button', { name: '7 days' }).getAttribute('aria-pressed')).toBe('true')
  })
})
