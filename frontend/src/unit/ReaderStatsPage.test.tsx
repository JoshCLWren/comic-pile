/**
 * Issue #5694: Reader Stats must render truthful, owner-scoped aggregates with
 * a non-color-only calendar, accurate read/issue labels and honest empty,
 * loading and error states.
 */
import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import ReaderStatsPage from '../pages/ReaderStatsPage'
import type { ReaderStats } from '../services/api-reader-stats'

const getMock = vi.hoisted(() => vi.fn())

vi.mock('../services/api-reader-stats', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../services/api-reader-stats')>()
  return { ...actual, readerStatsApi: { get: getMock } }
})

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
        <ReaderStatsPage />
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

beforeEach(() => {
  getMock.mockReset()
})

describe('ReaderStatsPage (#5694)', () => {
  it('shows streaks, separated read/issue totals and an accessible calendar', async () => {
    getMock.mockResolvedValue(stats())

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

  it('reports an empty period without treating it as a load failure', async () => {
    getMock.mockResolvedValue(stats({
      total_reads: 0,
      distinct_issues: 0,
      calendar: stats().calendar.map((day) => ({ ...day, reads: 0 })),
      top_series: [],
      rated_issues: 0,
      average_rating: null,
    }))

    renderPage()

    expect(await screen.findByText('No recorded reads in this period')).toBeDefined()
    expect(screen.queryByRole('alert')).toBeNull()
    // An empty period omits the zero-value dashboard instead of showing a wall of cards.
    expect(screen.queryByText('Current streak')).toBeNull()
    expect(screen.queryByText('Reading calendar')).toBeNull()
    expect(screen.queryByTestId('reader-stats-calendar')).toBeNull()
  })

  it('distinguishes a reader with no History from an empty period', async () => {
    getMock.mockResolvedValue(stats({
      has_any_history: false,
      total_reads: 0,
      distinct_issues: 0,
      calendar: stats().calendar.map((day) => ({ ...day, reads: 0 })),
      top_series: [],
      rated_issues: 0,
      average_rating: null,
    }))

    renderPage()

    expect(await screen.findByText('No recorded history yet')).toBeDefined()
    expect(screen.queryByText('No recorded reads in this period')).toBeNull()
    expect(screen.queryByRole('alert')).toBeNull()
    expect(screen.queryByTestId('reader-stats-calendar')).toBeNull()
  })

  it('keeps a failed load distinct from an empty period and recovers on Retry', async () => {
    getMock
      .mockRejectedValueOnce(new Error('network down'))
      .mockResolvedValueOnce(stats({ total_reads: 1, calendar: stats().calendar.slice(0, 1) }))

    renderPage()

    expect(await screen.findByRole('alert')).toHaveTextContent('Failed to load reading stats')
    await userEvent.click(screen.getByRole('button', { name: 'Retry' }))
    await waitFor(() => expect(screen.queryByRole('alert')).toBeNull())
    expect(await screen.findByText('Completed reads')).toBeDefined()
    expect(getMock).toHaveBeenCalledTimes(2)
  })

  it('requests a bounded range when the reader changes the date range', async () => {
    getMock.mockResolvedValue(stats())

    renderPage()
    await screen.findByText('Completed reads')

    await userEvent.click(screen.getByRole('button', { name: '7 days' }))
    await waitFor(() => expect(getMock).toHaveBeenLastCalledWith(7))
    expect(screen.getByRole('button', { name: '7 days' }).getAttribute('aria-pressed')).toBe('true')
  })
})
