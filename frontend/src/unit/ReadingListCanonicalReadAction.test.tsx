import { render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom'
import { afterEach, describe, expect, it } from 'vitest'
import ReadingListEditorPage from '../pages/ReadingListEditorPage'
import type { CustomCBL } from '../services/api-custom-cbl'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'

let transport: ReadingListTransport

function entry(
  position: number,
  issueId: number,
  overrides: Partial<CustomCBL['entries'][number]> = {},
): CustomCBL['entries'][number] {
  return {
    id: issueId + 1000,
    position,
    issue_id: issueId,
    thread_id: 6,
    series_name: 'Mapped Series',
    issue_number: String(position + 1),
    status: 'unread',
    gate: 'none',
    skipped: false,
    checkpoint_target_issue_ids: [],
    ...overrides,
  }
}

function listWith(entries: CustomCBL['entries'], id = 12): CustomCBL {
  return {
    id,
    name: 'Fixture list twelve',
    description: '',
    mode: 'loose',
    issue_count: entries.length,
    updated_at: 'v1',
    created_at: 'v1',
    user_id: 1,
    entries,
  }
}

function LocationProbe() {
  const location = useLocation()
  return <output data-testid="canonical-location">{location.pathname}{location.search}</output>
}

function renderCanonical(list: CustomCBL) {
  const handlers: HandlerMap = {
    'GET /api/v2/reading-lists': () => ({
      data: [{ id: list.id, name: list.name, description: '', mode: list.mode, issue_count: list.issue_count, updated_at: 'v1' }],
    }),
    [`GET /api/v2/reading-lists/${list.id}`]: () => ({ data: list }),
    [`GET /api/v2/reading-lists/${list.id}/abandonments`]: () => ({ data: { operations: [] } }),
    [`GET /api/v2/reading-lists/${list.id}/replacement-snapshots/latest`]: () => ({
      status: 404, data: { detail: 'No reversible replacement' },
    }),
    'POST /api/v2/queue-exclusions/status:check': () => ({ data: { excluded_thread_ids: [], active_thread_ids: [6] } }),
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
    'GET /api/v2/releases/sources': () => ({ data: [] }),
    'GET /api/v2/releases/sources/candidates': () => ({ data: { candidates: [] } }),
    'GET /api/v2/releases/sync/status': () => ({ data: {} }),
    [`GET /api/v2/reading-lists/${list.id}/sharedDefinition`]: () => ({ data: { definition: null } }),
    [`GET /api/v2/reading-lists/${list.id}/reader`]: () => ({
      data: {
        list_id: list.id,
        name: list.name,
        mode: list.mode,
        entries: list.entries.map((item) => ({
          ...item,
          availability: item.status === 'read' ? 'read' : 'available',
          checkpoint_target_issue_ids: [],
          explanation: null,
        })),
      },
    }),
    'GET /api/v2/reading-graph': () => ({
      data: {
        affected_lists: [], affected_threads: [], cycles: [], cyclic_issue_ids: [],
        repairs: [], status: 'ok', unresolved_reference_count: 0,
      },
    }),
    'GET /api/v2/tags/effective/threads/6/issues': () => ({ data: { thread_id: 6, issues: [] } }),
    'GET /api/v2/tags/effective/issues/55': () => ({
      data: { target_type: 'Issue', target_id: 55, direct_tags: [], effective_tags: [] },
    }),
    'GET /api/v2/tags/effective/issues/56': () => ({
      data: { target_type: 'Issue', target_id: 56, direct_tags: [], effective_tags: [] },
    }),
    'GET /api/v2/issues/55/reader-context': () => ({ data: null }),
    'GET /api/v2/issues/56/reader-context': () => ({ data: null }),
  }
  transport = installReadingListTransport(handlers)
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={[`/reading-lists/${list.id}`]}>
        <Routes>
          <Route path="/reading-lists/:id" element={<ReadingListEditorPage />} />
        </Routes>
        <LocationProbe />
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  expect(unhandled).toEqual([])
})

describe('ReadingListEditorPage canonical read action', () => {
  it('offers Start reading to the canonical reader with real progress and the next unread issue', async () => {
    renderCanonical(listWith([entry(0, 55), entry(1, 56)]))

    const action = await screen.findByRole('link', { name: 'Start reading' })
    expect(action).toHaveAttribute('href', '/reading-lists/12?view=reader')
    const summary = screen.getByTestId('reading-list-start-reading')
    expect(summary).toHaveTextContent('0 of 2 read')
    expect(summary).toHaveTextContent('Next unread: Mapped Series #1')
  })

  it('offers Continue reading after progress and skips already-read entries', async () => {
    const user = userEvent.setup()
    renderCanonical(listWith([
      entry(0, 55, { status: 'read' }),
      entry(1, 56, { issue_number: '9' }),
    ]))

    const action = await screen.findByRole('link', { name: 'Continue reading' })
    expect(action).toHaveAttribute('href', '/reading-lists/12?view=reader')
    expect(screen.getByTestId('reading-list-start-reading')).toHaveTextContent('1 of 2 read')
    expect(screen.getByTestId('reading-list-start-reading')).toHaveTextContent('Next unread: Mapped Series #9')

    await user.click(action)
    await waitFor(() => {
      expect(screen.getByTestId('canonical-location')).toHaveTextContent('/reading-lists/12?view=reader')
    })
  })

  it('ignores skipped entries for progress and completes the next-unread pointer honestly', async () => {
    renderCanonical(listWith([
      entry(0, 55, { status: 'read' }),
      entry(1, 56, { status: 'read' }),
      entry(2, 57, { status: 'unread', skipped: true }),
    ]))

    const action = await screen.findByRole('link', { name: 'Open reading list' })
    expect(action).toHaveAttribute('href', '/reading-lists/12?view=reader')
    const summary = screen.getByTestId('reading-list-start-reading')
    expect(summary).toHaveTextContent('2 of 2 read')
    expect(summary).toHaveTextContent('Every active issue in this list is read.')
    expect(summary).not.toHaveTextContent('Next unread:')
  })

  it('shows no read action for an empty list instead of a fake progress entry', async () => {
    renderCanonical(listWith([]))

    await screen.findByRole('heading', { name: 'Edit Reading List' })
    expect(screen.queryByTestId('reading-list-start-reading')).not.toBeInTheDocument()
  })
})
