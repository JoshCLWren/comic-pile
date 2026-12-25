import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { cleanup, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { ReadingListReader } from '../components/ReadingListReader'
import type { ReadingListReader as ReaderView } from '../services/api-custom-cbl'
import type { IssueCard } from '../services/issueCardsApi'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'

let transport: ReadingListTransport
let servedView: ReaderView

type Entry = NonNullable<ReaderView['entries']>[number]

const view: ReaderView = { list_id: 2, name: 'Julix', mode: 'strict', entries: [] }

function baseEntry(): Entry {
  return {
    id: 1,
    position: 1,
    issue_id: 1,
    thread_id: 1,
    series_name: 'Series 1',
    issue_number: '1',
    status: 'unread',
    gate: 'none',
    skipped: false,
    is_checkpoint: false,
    availability: 'available',
    checkpoint_target_issue_ids: [],
  }
}

function transitEntry(
  issueId: number,
  position: number,
  overrides: Partial<Entry> = {},
): Entry {
  return {
    ...baseEntry(),
    id: issueId,
    issue_id: issueId,
    position,
    thread_id: 200 + position,
    series_name: `Series ${position}`,
    issue_number: String(position),
    status: 'unread',
    availability: 'available',
    skipped: false,
    explanation: undefined,
    ...overrides,
  }
}

function cardFor(issueId: number): IssueCard {
  const entry = servedView.entries?.find((row) => row.issue_id === issueId)
  if (entry) {
    return {
      issue_id: issueId, thread_id: entry.thread_id, thread_title: entry.series_name,
      issue_number: entry.issue_number, status: entry.status, rating: null,
      mapping_state: 'unmapped', has_confirmed_identity: false,
    }
  }
  return {
    issue_id: issueId, thread_id: 1, thread_title: 'Series', issue_number: '1',
    status: 'unread', rating: null, mapping_state: 'unmapped', has_confirmed_identity: false,
  }
}

function mount() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <ReadingListReader listId={2} recoveryEnabled />
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

function cardCalls() { return transport.calls('POST /api/v2/issues/cards') }

beforeEach(() => {
  servedView = structuredClone(view)
  const handlers: HandlerMap = {
    'GET /api/v2/reading-lists/2/reader': (): LedgerResponse => ({ data: structuredClone(servedView) }),
    'POST /api/v2/issues/cards': (request) => {
      const body = jsonBody<{ issue_ids: number[] }>(request)
      return { data: { items: body.issue_ids.map(cardFor) } }
    },
    'GET /api/v2/reading-lists/2/sharedDefinition': () => ({ data: { definition: null } }),
    'GET /api/v2/reading-graph': () => ({
      data: {
        affected_lists: [], affected_threads: [], cycles: [], cyclic_issue_ids: [],
        repairs: [], status: 'ok', unresolved_reference_count: 0,
      },
    }),
  }
  for (let id = 1; id <= 460; id += 1) {
    handlers[`GET /api/v2/tags/effective/threads/${id}/issues`] = () => ({ data: { thread_id: id, issues: [] } })
    handlers[`GET /api/v2/tags/effective/issues/${id}`] = () => ({
      data: { target_type: 'Issue', target_id: id, direct_tags: [], effective_tags: [] },
    })
    handlers[`GET /api/v2/issues/${id}/reader-context`] = () => ({ data: null })
    handlers[`GET /api/v2/issues/${id}/comicvine`] = () => ({
      data: {
        comicvine_issue_id: null, comicvine_url: null, series_name: null, series_id: null,
        issue_number: null, name: null, description: null, image_url: null,
        cover_date: null, store_date: null,
        creators: [], story_arcs: [], related_characters: [], related_teams: [], related_creators: [],
      },
    })
    handlers[`GET /api/v2/comicvine/issues/${id}/identity`] = () => ({
      data: {
        issue_id: id, thread_id: 1, thread_title: 'Series', has_confirmed_identity: false,
        comicvine_issue_id: null, confirmed_mappings: [], candidate_mappings: [], has_unresolved: false,
      },
    })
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

it('#6640 keeps the full compact list beside one bounded strict neighborhood and names the exact server blocker', async () => {
  const strictNames = ['Justice League America', 'Justice League Europe', 'Justice League Europe', 'Justice League America', 'Justice League Europe', 'Justice League America']
  const strictNumbers = ['33', '9', '10', '34', '11', '35']
  const entries = Array.from({ length: 12 }, (_, index) => {
    const position = index + 1
    const issueId = 100 + position
    if (position < 7) {
      return transitEntry(issueId, position, { thread_id: 150, series_name: 'Earlier Adventures', status: 'read', availability: 'read' })
    }
    const crossing = position - 7
    const threadId = crossing % 2 === 0 ? 201 : 202
    if (position === 9) {
      return transitEntry(issueId, position, {
        thread_id: 202,
        series_name: strictNames[crossing],
        issue_number: strictNumbers[crossing],
      })
    }
    if (position === 10) {
      return transitEntry(issueId, position, {
        thread_id: 201,
        series_name: strictNames[crossing],
        issue_number: strictNumbers[crossing],
        availability: 'blocked',
        explanation: {
          is_blocked: true,
          blocking_reasons: [],
          blocking_dependencies: [{
            issue_id: 109,
            thread_id: 202,
            thread_title: 'Justice League Europe',
            issue_number: '10',
            label: 'Strict order in Julix: waiting on Justice League Europe #10',
          }],
        },
      })
    }
    return transitEntry(issueId, position, {
      thread_id: threadId,
      series_name: strictNames[crossing],
      issue_number: strictNumbers[crossing],
      availability: position < 9 ? 'read' : 'blocked',
      status: position < 9 ? 'read' : 'unread',
      explanation: {
        is_blocked: position > 9,
        blocking_reasons: [],
        blocking_dependencies: [],
      },
    })
  })
  servedView = { ...view, name: 'Julix / Breakdowns', mode: 'strict', entries }
  mount()

  expect(await screen.findByTestId('reading-list-transit-map')).toBeVisible()
  expect(screen.getAllByTestId('reading-list-reader-entry')).toHaveLength(12)
  expect(screen.getByTestId('reading-list-transit-range')).toHaveTextContent('Positions 7–12 of 12')
  expect(screen.getAllByTestId('reading-list-transit-stop')).toHaveLength(6)
  expect(screen.getAllByTestId('reading-list-transit-track').map((track) => track.getAttribute('data-thread-id'))).toEqual(['201', '202'])
  expect(screen.getByRole('button', { name: 'Position 9: Justice League Europe #10' })).toHaveAttribute('aria-pressed', 'true')
  expect(screen.getByTestId('reading-list-transit-selected')).toHaveTextContent('Position 9 · Justice League Europe #10')

  await userEvent.click(screen.getByRole('button', { name: 'Show Justice League America issue 34, position 10, in the bounded transit map' }))
  const selected = screen.getByTestId('reading-list-transit-selected')
  expect(selected).toHaveTextContent('Position 10 · Justice League America #34')
  expect(within(selected).getByText('Strict order in Julix: waiting on Justice League Europe #10')).toBeVisible()
  expect(screen.getByRole('button', { name: 'Position 10: Justice League America #34' })).toHaveAttribute('aria-pressed', 'true')
  expect(screen.getAllByTestId('reading-list-reader-entry')).toHaveLength(12)
  await waitFor(() => expect(cardCalls()).toHaveLength(1))
})

it('#6640 names a server-supplied loose after_previous blocker without inventing a Hold from adjacency', async () => {
  const entries = [
    transitEntry(201, 90, { thread_id: 301, series_name: 'Ultimate Black Panther', issue_number: '19', availability: 'available' }),
    transitEntry(202, 91, {
      thread_id: 302,
      series_name: 'Ultimate Spider-Man',
      issue_number: '20',
      gate: 'after_previous',
      availability: 'blocked',
      explanation: {
        is_blocked: true,
        blocking_reasons: [],
        blocking_dependencies: [{
          issue_id: 201,
          thread_id: 301,
          thread_title: 'Ultimate Black Panther',
          issue_number: '19',
          label: 'After earlier unread issue in this list: Ultimate Black Panther #19',
        }],
      },
    }),
  ]
  servedView = { ...view, name: 'Loose long list', mode: 'loose', entries }
  mount()
  expect(await screen.findByTestId('reading-list-transit-map')).toBeVisible()

  const selected = screen.getByTestId('reading-list-transit-selected')
  expect(selected).toHaveTextContent('Position 90 · Ultimate Black Panther #19')
  expect(within(selected).queryByRole('list', { name: 'Selected issue blockers' })).not.toBeInTheDocument()

  await userEvent.click(screen.getByRole('button', { name: 'Show Ultimate Spider-Man issue 20, position 91, in the bounded transit map' }))
  expect(screen.getByTestId('reading-list-transit-selected')).toHaveTextContent('After earlier unread issue in this list: Ultimate Black Panther #19')
})

it('#6640 does not manufacture a blocker when the server keeps a loose adjacent issue available', async () => {
  const entries = [
    transitEntry(201, 90, { thread_id: 301, series_name: 'Ultimate Black Panther', issue_number: '19' }),
    transitEntry(202, 91, {
      thread_id: 302,
      series_name: 'Ultimate Spider-Man',
      issue_number: '20',
      gate: 'after_previous',
      availability: 'available',
    }),
  ]
  servedView = { ...view, name: 'Loose long list', mode: 'loose', entries }
  mount()
  expect(await screen.findByTestId('reading-list-transit-map')).toBeVisible()

  await userEvent.click(screen.getByRole('button', { name: 'Show Ultimate Spider-Man issue 20, position 91, in the bounded transit map' }))
  const selected = screen.getByTestId('reading-list-transit-selected')
  expect(selected).toHaveTextContent('Status: Available now')
  expect(within(selected).queryByRole('list', { name: 'Selected issue blockers' })).not.toBeInTheDocument()
  expect(screen.getByTestId('reading-list-transit-range')).toHaveTextContent('All 2 positions shown')
})

it('#6640 exposes the map affordance on narrow presentation without changing compact selection state', async () => {
  servedView = { ...view, mode: 'loose', entries: [
    transitEntry(201, 1, { thread_id: 301, series_name: 'First Series' }),
    transitEntry(202, 2, { thread_id: 302, series_name: 'Second Series' }),
  ] }
  mount()
  const toggle = await screen.findByRole('button', { name: 'Show nearby map' })
  expect(toggle).toHaveAttribute('aria-expanded', 'false')
  await userEvent.click(toggle)
  expect(screen.getByRole('button', { name: 'Hide nearby map' })).toHaveAttribute('aria-expanded', 'true')
  expect(screen.getByRole('button', { name: 'Position 2: Second Series #2' })).toBeEnabled()
  await userEvent.click(screen.getByRole('button', { name: 'Position 2: Second Series #2' }))
  expect(screen.getByTestId('reading-list-transit-selected')).toHaveTextContent('Position 2 · Second Series #2')
  expect(screen.getAllByTestId('reading-list-reader-entry')).toHaveLength(2)
})

it('#6646 restores transit scroll through the page scroller via the scroll coordinator, never window.scrollTo', async () => {
  // Production scrolls #root (`window.scrollY` stays 0); the reader must read
  // and restore that offset through the single-owner scroll helpers.
  const root = document.createElement('div')
  root.id = 'root'
  root.scrollTop = 999
  document.body.appendChild(root)
  Object.defineProperty(window, 'scrollY', { value: 0, configurable: true })
  const windowScrollTo = vi.spyOn(window, 'scrollTo')
  window.history.replaceState(
    { transit: { listId: 2, issueId: 201, mapOpen: false, viewport: { full: false, anchor: null }, y: 321, focus: 'map-toggle' } },
    '',
    '/?view=reader',
  )
  try {
    servedView = { ...view, mode: 'loose', entries: [
      transitEntry(201, 1, { thread_id: 301, series_name: 'First Series' }),
    ] }
    mount()
    expect(await screen.findByTestId('reading-list-transit-map')).toBeVisible()
    await waitFor(() => expect(root.scrollTop).toBe(321))
    expect(windowScrollTo).not.toHaveBeenCalled()
    // The snapshot writer captures the page-scroller offset, not window.scrollY.
    root.scrollTop = 456
    window.dispatchEvent(new Event('scroll'))
    expect(window.history.state?.transit?.y).toBe(456)
    expect(window.history.state?.transit?.issueId).toBe(201)
  } finally {
    window.history.replaceState(null, '', '/')
    root.remove()
    windowScrollTo.mockRestore()
  }
})

it('#6735 labels reader transit ranges with the saved total when skipped entries are hidden', async () => {
  // 130 saved positions, 23 skipped spread through the list. The reader
  // omits skipped entries from the map input, so saved positions must be
  // labelled against 130 — never "125–130 of 107".
  const skippedPositions = new Set(Array.from({ length: 23 }, (_, k) => 4 + k * 5))
  const entries = Array.from({ length: 130 }, (_, index) => {
    const position = index + 1
    return transitEntry(100 + position, position, { skipped: skippedPositions.has(position) })
  })
  servedView = { ...view, mode: 'loose', entries }
  mount()

  expect(await screen.findByTestId('reading-list-transit-map')).toBeVisible()
  expect(screen.getAllByTestId('reading-list-reader-entry')).toHaveLength(107)
  const range = screen.getByTestId('reading-list-transit-range')
  expect(range).toHaveTextContent('Positions 1–7 of 130')
  expect(range.textContent).not.toContain('of 107')

  await userEvent.click(screen.getByRole('button', { name: 'Show Series 130 issue 130, position 130, in the bounded transit map' }))
  expect(screen.getByTestId('reading-list-transit-range')).toHaveTextContent('Positions 125–130 of 130')
  expect(screen.getByTestId('reading-list-transit-range').textContent).not.toContain('of 107')
  expect(screen.getByTestId('reading-list-transit-announcer')).toHaveTextContent('Position 130 of 130 selected: Series 130 #130')
  expect(screen.getByTestId('reading-list-transit-selected')).toHaveTextContent('Position 130 · Series 130 #130')
})
