import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { cleanup, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import type { ReadingListReader as ReaderView } from '../services/api-custom-cbl'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'

let transport: ReadingListTransport

const syntheticList = {
  id: 9,
  user_id: 1,
  name: 'Synthetic List',
  description: '',
  mode: 'strict' as const,
  issue_count: 1,
  created_at: '2026-11-29T00:00:00Z',
  updated_at: '2026-11-29T00:00:00Z',
  entries: [{
    id: 1,
    position: 0,
    issue_id: 9001,
    thread_id: 4101,
    series_name: 'Synthetic Series',
    issue_number: '109',
    status: 'unread' as const,
    is_checkpoint: false,
    gate: 'none' as const,
    skipped: false,
  }],
}

const readerView: ReaderView = {
  list_id: 9,
  name: 'Synthetic List',
  mode: 'strict',
  entries: [{
    id: 1,
    position: 1,
    issue_id: 9001,
    thread_id: 4101,
    series_name: 'Synthetic Series',
    issue_number: '109',
    status: 'unread',
    gate: 'none',
    skipped: false,
    is_checkpoint: false,
    availability: 'blocked',
    checkpoint_target_issue_ids: [],
    explanation: {
      is_blocked: true,
      blocking_reasons: ['Strict order in Synthetic List: waiting on an earlier issue'],
      blocking_dependencies: [],
    },
  }],
}

function LocationProbe() {
  const location = useLocation()
  return <output data-testid="location">{location.pathname}{location.search}</output>
}

function renderReader() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: 30_000 }, mutations: { retry: false } },
  })
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={['/reading-lists/9?view=reader']}>
        <Routes>
          <Route
            path="/reading-lists/:id"
            element={<CustomCBLBuilder initialListId={9} lockListSelection />}
          />
        </Routes>
        <LocationProbe />
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

beforeEach(() => {
  const handlers: HandlerMap = {
    'GET /api/v2/reading-lists': () => ({ data: [syntheticList] }),
    'GET /api/v2/reading-lists/9': () => ({ data: syntheticList }),
    'GET /api/v2/reading-lists/9/reader': () => ({ data: readerView }),
    'GET /api/v2/reading-lists/9/sharedDefinition': () => ({ data: { definition: null } }),
    'GET /api/v2/reading-lists/9/replacement-snapshots/latest': () => ({ data: null }),
    'GET /api/v2/reading-graph': () => ({
      data: {
        affected_lists: [], affected_threads: [], cycles: [], cyclic_issue_ids: [],
        repairs: [], status: 'ok', unresolved_reference_count: 0,
      },
    }),
    'POST /api/v2/issues/cards': () => ({
      data: {
        items: [{
          issue_id: 9001, thread_id: 4101, thread_title: 'Synthetic Series', issue_number: '109',
          status: 'unread', rating: null, mapping_state: 'unmapped',
          has_confirmed_identity: false, cover_image_url: null,
        }],
      },
    }),
    'GET /api/v2/tags/effective/threads/4101/issues': () => ({ data: { thread_id: 4101, issues: [] } }),
    'GET /api/v2/tags/effective/issues/9001': () => ({
      data: { target_type: 'Issue', target_id: 9001, direct_tags: [], effective_tags: [] },
    }),
    'GET /api/v2/issues/9001/reader-context': () => ({ data: null }),
    'GET /api/v2/issues/9001/comicvine': () => ({
      data: {
        comicvine_issue_id: null, comicvine_url: null, series_name: null, series_id: null,
        issue_number: null, name: null, description: null, image_url: null,
        cover_date: null, store_date: null,
        creators: [], story_arcs: [], related_characters: [], related_teams: [], related_creators: [],
      },
    }),
    'GET /api/v2/comicvine/issues/9001/identity': () => ({
      data: {
        issue_id: 9001, thread_id: 4101, thread_title: 'Synthetic Series',
        has_confirmed_identity: false, comicvine_issue_id: null,
        confirmed_mappings: [], candidate_mappings: [], has_unresolved: false,
      },
    }),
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

describe('Reading List reader intent', () => {
  it('reveals the editor when a recovery link returns to the same canonical route', async () => {
    const user = userEvent.setup()
    renderReader()

    // The real reader's first-actionable banner carries the recovery deep
    // link back to the canonical list route (the former stub link).
    const banner = await screen.findByTestId('reading-list-first-actionable')
    expect(banner).toBeVisible()
    expect(within(banner).getByTestId('recovery-review-reading-order')).toHaveAttribute('href', '/reading-lists/9')
    expect(screen.getByRole('button', { name: 'Close list reader' })).toBeVisible()
    expect(screen.getByTestId('location')).toHaveTextContent('/reading-lists/9?view=reader')
    const editorRow = await screen.findByTestId('reading-list-entry')
    expect(editorRow).toHaveTextContent('Synthetic Series #109')
    await waitFor(() => expect(editorRow).not.toHaveFocus())

    await user.click(within(banner).getByTestId('recovery-review-reading-order'))

    expect(screen.queryByTestId('reading-list-first-actionable')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Read this list' })).toBeVisible()
    expect(screen.getByTestId('location')).toHaveTextContent('/reading-lists/9')

    await user.click(screen.getByRole('button', { name: 'Read this list' }))
    expect(await screen.findByTestId('reading-list-first-actionable')).toBeVisible()
    expect(screen.getByTestId('location')).toHaveTextContent('/reading-lists/9?view=reader')
  })
})
