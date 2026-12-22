import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import SearchPage from '../pages/SearchPage'
import { ToastProvider } from '../contexts/ToastProvider'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'
import type { ThreadListItem } from '../types'
import type { CreatorListResponse } from '../services/api-creators'

let transport: ReadingListTransport
let servedThreads: ThreadListItem[]
let servedCompleted: ThreadListItem[]
let servedCBLs: Array<{ id: number; name: string; issue_count: number; description: string | null; mode: string; updated_at: string }>
let servedCreators: CreatorListResponse
let failActiveOnce: boolean
let failCompletedOnce: boolean
let failCBLsOnce: boolean
let failCreatorsOnce: boolean

function creatorsResponse(items: CreatorListResponse['items']): CreatorListResponse {
  return {
    items,
    total: items.length,
    limit: items.length,
    offset: 0,
    coverage: {
      rated_issues_total: 0,
      rated_issues_with_creator_metadata: 0,
      ratings_complete: false,
      read_unrated_complete: false,
      read_unrated_issues_total: 0,
      read_unrated_issues_with_creator_metadata: 0,
      unread_issues_total: 0,
      unread_issues_with_creator_metadata: 0,
      upcoming_complete: false,
    },
  }
}

function threadRow(id: number, title: string, totalIssues: number): ThreadListItem {
  return {
    id, title, status: id === 2 ? 'completed' : 'active', queue_position: id,
    issues_remaining: totalIssues, total_issues: totalIssues, is_blocked: false,
    blocking_reasons: [], created_at: '2024-01-01T00:00:00Z', last_activity_at: null,
    manual_creator_credits: [], tags: [],
  }
}

function renderPage() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return render(
    <QueryClientProvider client={client}>
      <ToastProvider>
        <MemoryRouter><SearchPage /></MemoryRouter>
      </ToastProvider>
    </QueryClientProvider>,
  )
}

function activeCalls() {
  return transport.ledger.requests().filter(
    (r) => r.method === 'GET' && r.path === '/api/v2/threads' && r.query.collection?.[0] !== 'completed',
  )
}
function completedCalls() {
  return transport.ledger.requests().filter(
    (r) => r.method === 'GET' && r.path === '/api/v2/threads' && r.query.collection?.[0] === 'completed',
  )
}
function cblCalls() {
  return transport.ledger.requests().filter((r) => r.method === 'GET' && r.path === '/api/v2/reading-lists')
}
function creatorCalls() {
  return transport.ledger.requests().filter((r) => r.method === 'GET' && r.path === '/api/v2/creators')
}

beforeEach(() => {
  servedThreads = []
  servedCompleted = []
  servedCBLs = []
  servedCreators = creatorsResponse([])
  failActiveOnce = false; failCompletedOnce = false; failCBLsOnce = false; failCreatorsOnce = false
  const handlers: HandlerMap = {
    'GET /api/v2/threads': (request) => {
      const completed = request.query.collection?.[0] === 'completed'
      if (completed && failCompletedOnce) {
        failCompletedOnce = false
        return { status: 500, data: { detail: 'completed down' } }
      }
      if (!completed && failActiveOnce) {
        failActiveOnce = false
        return { status: 500, data: { detail: 'active down' } }
      }
      const term = request.query.search?.[0]?.toLowerCase()
      const rows = (completed ? servedCompleted : servedThreads)
        .filter((row) => !term || row.title.toLowerCase().includes(term))
      return { data: { threads: rows, next_page_token: null, total_count: rows.length, active_count: rows.length, filtered_count: rows.length } }
    },
    'GET /api/v2/reading-lists': () => {
      if (failCBLsOnce) {
        failCBLsOnce = false
        return { status: 500, data: { detail: 'lists down' } }
      }
      return { data: servedCBLs }
    },
    'GET /api/v2/creators': () => {
      if (failCreatorsOnce) {
        failCreatorsOnce = false
        return { status: 500, data: { detail: 'creators down' } }
      }
      return { data: servedCreators }
    },
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

describe('SearchPage', () => {
  it('prompts for a query before searching', () => {
    renderPage()
    expect(screen.getByRole('heading', { name: 'Search' })).toBeInTheDocument()
    expect(screen.getByText(/Enter a search term/i)).toBeInTheDocument()
  })

  it('shows categorized results for owned series, reading lists and creators', async () => {
    servedThreads = [threadRow(1, 'Saga', 10)]
    servedCompleted = [threadRow(2, 'Saga Deluxe', 2)]
    servedCBLs = [{ id: 7, name: 'Saga Reading List', issue_count: 12, description: null, mode: 'strict', updated_at: '2026-01-01' }]
    servedCreators = creatorsResponse([{ canonical_creator_key: 'creator:1', display_name: 'Saga Vaughan', normalized_roles: ['writer'], ratings_count: 5, average_rating: 4.5 }])

    renderPage()
    const user = userEvent.setup()
    await user.type(screen.getByLabelText(/Search your collection/i), 'Saga')

    await waitFor(() => expect(screen.getByRole('link', { name: /Saga Reading List/i })).toHaveAttribute('href', '/reading-lists/7'))
    await waitFor(() => expect(screen.getByRole('link', { name: /Saga Vaughan/i })).toHaveAttribute('href', '/creators/creator%3A1'))
    expect(screen.getByRole('link', { name: /^SagaSeries$/ })).toHaveAttribute('href', '/thread/1')
    expect(screen.getByRole('link', { name: /^Saga DeluxeCompleted series$/ })).toHaveAttribute('href', '/thread/2')
  })

  it('shows retry when a category fails', async () => {
    failActiveOnce = true
    renderPage()
    const user = userEvent.setup()
    await user.type(screen.getByLabelText(/Search your collection/i), 'X')

    await waitFor(() => expect(screen.getByText(/Active series could not be loaded/i)).toBeInTheDocument())
    expect(screen.getByRole('button', { name: 'Retry' })).toBeInTheDocument()
  })

  async function search(term: string) {
    renderPage()
    const user = userEvent.setup()
    fireEvent.change(screen.getByLabelText(/Search your collection/i), { target: { value: term } })
    return user
  }

  function resolveAllEmpty() {
    servedThreads = []
    servedCompleted = []
    servedCBLs = []
    servedCreators = creatorsResponse([])
  }

  it('shows an empty message in every category when nothing matches', async () => {
    resolveAllEmpty()
    await search('zzz')

    await waitFor(() => expect(screen.getByText('No matching comics or series found.')).toBeInTheDocument())
    expect(screen.getByText('No matching Reading Lists found.')).toBeInTheDocument()
    expect(screen.getByText('No matching creators found.')).toBeInTheDocument()
    expect(screen.getAllByText('0 results')).toHaveLength(3)
  })

  it('retries both series lookups when active and completed series both fail', async () => {
    resolveAllEmpty()
    failActiveOnce = true; failCompletedOnce = true
    const user = await search('Saga')

    const series = await screen.findByRole('region', { name: 'Comics & series' })
    await waitFor(() => expect(within(series).getByText('Could not load this category.')).toBeInTheDocument())
    await waitFor(() => expect(activeCalls()).toHaveLength(1))
    expect(completedCalls()).toHaveLength(1)

    await user.click(within(series).getByRole('button', { name: 'Retry' }))
    await waitFor(() => expect(activeCalls()).toHaveLength(2))
    expect(completedCalls()).toHaveLength(2)
  })

  it('keeps active results visible and retries only the failed completed lookup', async () => {
    resolveAllEmpty()
    servedThreads = [threadRow(1, 'Saga', 10)]
    failCompletedOnce = true
    const user = await search('Saga')

    await waitFor(() => expect(screen.getByText(/Completed series could not be loaded/i)).toBeInTheDocument())
    expect(screen.getByRole('link', { name: /^SagaSeries$/ })).toHaveAttribute('href', '/thread/1')
    expect(screen.getByText('1 result')).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Retry' }))
    await waitFor(() => expect(completedCalls()).toHaveLength(2))
    expect(activeCalls()).toHaveLength(1)
  })

  it('keeps completed results visible and retries only the failed active lookup', async () => {
    resolveAllEmpty()
    failActiveOnce = true
    servedCompleted = [threadRow(2, 'Saga Deluxe', 2)]
    const user = await search('Saga')

    await waitFor(() => expect(screen.getByText(/Active series could not be loaded/i)).toBeInTheDocument())
    expect(screen.getByRole('link', { name: /^Saga DeluxeCompleted series$/ })).toHaveAttribute('href', '/thread/2')

    await user.click(screen.getByRole('button', { name: 'Retry' }))
    await waitFor(() => expect(activeCalls()).toHaveLength(2))
    expect(completedCalls()).toHaveLength(1)
  })

  it('retries the Reading Lists category on its own and uses singular issue wording', async () => {
    resolveAllEmpty()
    failCBLsOnce = true
    const user = await search('Saga')

    const lists = await screen.findByRole('region', { name: 'Reading Lists' })
    await waitFor(() => expect(within(lists).getByText('Could not load this category.')).toBeInTheDocument())
    servedCBLs = [{ id: 9, name: 'Saga Solo', issue_count: 1, description: null, mode: 'strict', updated_at: '2026-01-01' }]

    await user.click(within(lists).getByRole('button', { name: 'Retry' }))
    await waitFor(() => expect(within(lists).getByRole('link', { name: /Saga Solo/ })).toHaveAttribute('href', '/reading-lists/9'))
    expect(within(lists).getByText('1 issue')).toBeInTheDocument()
    expect(cblCalls()).toHaveLength(2)
  })

  it('keeps one Reading Lists and one Creators read across debounced search terms', async () => {
    // Both list fetches are term-independent (matches are filtered in memory),
    // so every term must share the canonical key instead of re-issuing an
    // identical request per keystroke round (#7620). Only the series searches,
    // whose term is a real server-side filter, run once per term.
    servedCBLs = [{ id: 7, name: 'Saga Reading List', issue_count: 12, description: null, mode: 'strict', updated_at: '2026-01-01' }]
    servedCreators = creatorsResponse([
      { canonical_creator_key: 'creator:1', display_name: 'Brian K. Vaughan', normalized_roles: ['writer'], ratings_count: 5, average_rating: 4.5 },
      { canonical_creator_key: 'creator:2', display_name: 'Alan Moore', normalized_roles: ['writer'], ratings_count: 4, average_rating: 4 },
    ])
    renderPage()
    const input = screen.getByLabelText(/Search your collection/i)

    fireEvent.change(input, { target: { value: 'Saga' } })
    await waitFor(() => expect(cblCalls()).toHaveLength(1))
    await waitFor(() => expect(creatorCalls()).toHaveLength(1))
    await waitFor(() => expect(screen.getByRole('link', { name: /Saga Reading List/i })).toBeInTheDocument())
    // The one directory page is on screen before the next term is typed, so a
    // later creator count can only come from a new request, never a stale one.
    expect(creatorCalls()).toHaveLength(1)

    fireEvent.change(input, { target: { value: 'Moore' } })
    await waitFor(() => expect(screen.getByRole('link', { name: /Alan Moore/ })).toBeInTheDocument())
    await waitFor(() => expect(activeCalls()).toHaveLength(2))
    expect(cblCalls()).toHaveLength(1)
    expect(creatorCalls()).toHaveLength(1)
    // The already-loaded list rows are re-hit-tested locally for the new term.
    expect(screen.queryByRole('link', { name: /Saga Reading List/ })).not.toBeInTheDocument()

    fireEvent.change(input, { target: { value: 'Vaughan' } })
    await waitFor(() => expect(screen.getByRole('link', { name: /Brian K. Vaughan/ })).toBeInTheDocument())
    await waitFor(() => expect(activeCalls()).toHaveLength(3))
    expect(cblCalls()).toHaveLength(1)
    expect(creatorCalls()).toHaveLength(1)
  })

  it('hit-tests the single creator directory page against the current term', async () => {
    // One bounded page (limit=50) is the whole read; the section renders only
    // the rows whose name contains the debounced term.
    servedCreators = creatorsResponse([
      { canonical_creator_key: 'creator:1', display_name: 'Brian K. Vaughan', normalized_roles: ['writer'], ratings_count: 5, average_rating: 4.5 },
      { canonical_creator_key: 'creator:2', display_name: 'Alan Moore', normalized_roles: ['writer'], ratings_count: 4, average_rating: 4 },
    ])
    renderPage()
    const input = screen.getByLabelText(/Search your collection/i)

    fireEvent.change(input, { target: { value: 'Moore' } })
    const creators = await screen.findByRole('region', { name: 'Creators' })
    await waitFor(() => expect(within(creators).getByText('Alan Moore')).toBeInTheDocument())
    expect(within(creators).queryByText('Brian K. Vaughan')).not.toBeInTheDocument()
    expect(within(creators).getByText('1 result')).toBeInTheDocument()
    expect(creatorCalls()).toHaveLength(1)
    expect(creatorCalls()[0]?.query).toEqual({ limit: ['50'] })

    fireEvent.change(input, { target: { value: 'Vaughan' } })
    await waitFor(() => expect(within(creators).getByText('Brian K. Vaughan')).toBeInTheDocument())
    expect(within(creators).queryByText('Alan Moore')).not.toBeInTheDocument()
    expect(within(creators).getByText('1 result')).toBeInTheDocument()
    expect(creatorCalls()).toHaveLength(1)
  })

  it('retries the creators category and renders unparseable creator keys as plain rows', async () => {
    resolveAllEmpty()
    failCreatorsOnce = true
    const user = await search('Vaughan')

    const creators = await screen.findByRole('region', { name: 'Creators' })
    await waitFor(() => expect(within(creators).getByText('Could not load this category.')).toBeInTheDocument())
    servedCreators = creatorsResponse([
      { canonical_creator_key: 'legacy-key', display_name: 'Unlinked Vaughan', normalized_roles: [], ratings_count: 0, average_rating: null },
      { canonical_creator_key: 'creator:2', display_name: 'Linked Vaughan', normalized_roles: ['writer', 'artist'], ratings_count: 1, average_rating: 4 },
    ])

    await user.click(within(creators).getByRole('button', { name: 'Retry' }))
    await waitFor(() => expect(within(creators).getByText('Unlinked Vaughan')).toBeInTheDocument())
    expect(within(creators).getByText('Creator')).toBeInTheDocument()
    expect(within(creators).queryByRole('link', { name: /Unlinked Vaughan/ })).not.toBeInTheDocument()
    expect(within(creators).getByRole('link', { name: /Linked Vaughan/ })).toHaveAttribute('href', '/creators/creator%3A2')
    expect(within(creators).getByText('writer, artist')).toBeInTheDocument()
    expect(creatorCalls()).toHaveLength(2)
  })
})
