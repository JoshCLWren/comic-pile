import type { ReactNode } from 'react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { cleanup, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { ReadingListHero } from '../components/readingLists/ReadingListHero'
import { ReadingListIndexGallery } from '../components/readingLists/ReadingListIndexGallery'
import { ReadingListTransitMap } from '../components/readingLists/ReadingListTransitMap'
import type {
  CustomCBLListItem,
  ReadingListReader as ReaderView,
} from '../services/api-custom-cbl'
import type { IssueCard } from '../services/issueCardsApi'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'

let transport: ReadingListTransport
let listResponder: () => LedgerResponse
let cardsResponder: (issueIds: number[]) => LedgerResponse

function cardCalls() { return transport.calls('POST /api/v2/issues/cards') }
function readerCalls() {
  return transport.ledger.requests().filter((r) => r.method === 'GET' && /^\/api\/v2\/reading-lists\/\d+\/reader$/.test(r.path))
}

const coverUrl = (issueId: number) => `https://comicvine.gamespot.com/issue-${issueId}.jpg`

function card(issueId: number, series: string): IssueCard {
  return {
    issue_id: issueId,
    thread_id: issueId,
    thread_title: series,
    issue_number: String(issueId),
    status: 'unread',
    rating: null,
    mapping_state: 'confirmed',
    has_confirmed_identity: true,
    cover_image_url: coverUrl(issueId),
  }
}

function entry(
  issueId: number,
  position: number,
  overrides: Partial<ReaderView['entries'][number]> = {},
): ReaderView['entries'][number] {
  return {
    id: issueId,
    position,
    issue_id: issueId,
    thread_id: issueId,
    series_name: `Series ${issueId}`,
    issue_number: String(issueId),
    status: 'unread',
    gate: 'none',
    skipped: false,
    is_checkpoint: false,
    availability: 'available',
    checkpoint_target_issue_ids: [],
    ...overrides,
  }
}

function reader(overrides: Partial<ReaderView> = {}): ReaderView {
  return { list_id: 7, name: 'Julix', mode: 'strict', entries: [], ...overrides }
}

function mount(node: ReactNode) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter>{node}</MemoryRouter>
    </QueryClientProvider>,
  )
  return client
}

beforeEach(() => {
  listResponder = () => ({ data: [] })
  cardsResponder = (ids) => ({ data: { items: ids.map((id) => card(id, `Series ${id}`)) } })
  const handlers: HandlerMap = {
    'GET /api/v2/reading-lists': () => listResponder(),
    'POST /api/v2/issues/cards': (request) => {
      const body = jsonBody<{ issue_ids: number[] }>(request)
      return cardsResponder(body.issue_ids)
    },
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

it('advertises the canonical next required issue and never relabels a blocked entry', async () => {
  const view = reader({
    entries: [
      entry(10, 1, {
        status: 'read',
        availability: 'read',
        explanation: {
          is_blocked: false,
          blocking_reasons: [],
          blocking_dependencies: [],
        },
      }),
      entry(20, 2, {
        availability: 'blocked',
        explanation: {
          is_blocked: true,
          blocking_reasons: ['Waiting for Series 10 #10'],
          blocking_dependencies: [],
        },
      }),
      entry(30, 3),
    ],
  })
  const cards = new Map([[30, card(30, 'Series 30')]])
  mount(<ReadingListHero view={view} cardsByIssue={cards} />)

  expect(screen.getByText('Next required issue')).toBeVisible()
  expect(screen.getByRole('link', { name: 'Read Series 30 #30' })).toBeVisible()
  expect(screen.getByTestId('reading-list-next-required')).toHaveAttribute('aria-current', 'step')
  expect(screen.getAllByText('Next required issue')).toHaveLength(1)
  expect(screen.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '1')
  expect(screen.getByRole('progressbar')).toHaveAttribute('aria-valuemax', '3')
  expect(screen.getByAltText('Next required cover for Series 30 #30')).toHaveAttribute('src', coverUrl(30))
})

it('shows every eligible loose-list entry and distinct empty/complete states', () => {
  const { rerender } = render(
    <MemoryRouter>
      <ReadingListHero
        view={reader({ mode: 'loose', entries: [entry(10, 1), entry(20, 2)] })}
        cardsByIssue={new Map()}
      />
    </MemoryRouter>,
  )
  expect(screen.getByText('Eligible now (2)')).toBeVisible()
  expect(screen.getByRole('link', { name: 'Read Series 10 #10' })).toBeVisible()
  expect(screen.getByRole('link', { name: 'Read Series 20 #20' })).toBeVisible()
  expect(screen.queryByTestId('reading-list-next-required')).not.toBeInTheDocument()

  rerender(
    <MemoryRouter>
      <ReadingListHero view={reader()} cardsByIssue={new Map()} />
    </MemoryRouter>,
  )
  expect(screen.getByText(/This list is empty/)).toBeVisible()

  rerender(
    <MemoryRouter>
      <ReadingListHero
        view={reader({ entries: [entry(10, 1, { status: 'read', availability: 'read' })] })}
        cardsByIssue={new Map()}
      />
    </MemoryRouter>,
  )
  expect(screen.getByText(/Complete/)).toBeVisible()
})

it('renders saved unattached lists with real covers and one bounded card batch', async () => {
  const lists: CustomCBLListItem[] = [
    {
      id: 7,
      name: 'Strict saved list',
      description: 'Held sequence',
      mode: 'strict',
      issue_count: 2,
      active_count: 2,
      read_count: 1,
      preview_issue_ids: [10, 20],
      updated_at: '2026-11-29T00:00:00Z',
    },
    {
      id: 8,
      name: 'Loose unattached list',
      description: null,
      mode: 'loose',
      issue_count: 1,
      active_count: 1,
      read_count: 0,
      preview_issue_ids: [30],
      updated_at: '2026-11-29T00:00:00Z',
    },
  ]
  listResponder = () => ({ data: lists })
  mount(<ReadingListIndexGallery />)

  expect(await screen.findByRole('link', { name: /Loose unattached list/ })).toBeVisible()
  expect(screen.getByText('Strict order')).toBeVisible()
  expect(screen.getByText('Loose order')).toBeVisible()
  await waitFor(() => expect(cardCalls()).toHaveLength(1))
  expect(jsonBody<{ issue_ids: number[] }>(cardCalls()[0]!)).toEqual({ issue_ids: [10, 20, 30] })
  expect(screen.getByAltText('Cover for Series 10 #10')).toHaveAttribute('src', coverUrl(10))
  expect(screen.getAllByRole('progressbar')[0]).toHaveAttribute('aria-valuenow', '1')
  expect(screen.getAllByRole('progressbar')[0]).toHaveAttribute('aria-valuemax', '2')
  // The index never opens full readers; summaries own progress and previews.
  expect(readerCalls()).toEqual([])
})

it('caps each list preview at five ids before the shared card batch', async () => {
  const overlong = Array.from({ length: 12 }, (_, index) => 100 + index)
  listResponder = () => ({
    data: [{
      id: 7,
      name: 'Overlong preview',
      description: null,
      mode: 'loose',
      issue_count: 12,
      active_count: 12,
      read_count: 0,
      preview_issue_ids: overlong,
      updated_at: '2026-12-12T00:00:00Z',
    }],
  })
  mount(<ReadingListIndexGallery />)

  await screen.findByRole('link', { name: /Overlong preview/ })
  await waitFor(() => expect(cardCalls()).toHaveLength(1))
  expect(jsonBody<{ issue_ids: number[] }>(cardCalls()[0]!)).toEqual({ issue_ids: overlong.slice(0, 5) })
  expect(screen.getAllByTestId('reading-list-cover-strip')[0]!.querySelectorAll('li')).toHaveLength(5)
})

it('shows a useful empty state when no saved Reading Lists exist', async () => {
  listResponder = () => ({ data: [] })
  mount(<ReadingListIndexGallery />)
  expect(await screen.findByText(/No saved Reading Lists yet/)).toBeVisible()
  expect(cardCalls()).toEqual([])
})

function thirteenLists(): CustomCBLListItem[] {
  return Array.from({ length: 13 }, (_, index) => {
    const position = index + 1
    const name =
      position === 7
        ? 'Gotham Noir CBL'
        : position === 8
          ? 'Hellboy Omnibus CBL'
          : `Archive List ${String(position).padStart(2, '0')}`
    const filled = position === 7 || position === 8
    return {
      id: 300 + position,
      name,
      description: null,
      mode: position === 7 ? 'strict' : 'loose',
      issue_count: filled ? 2 : 0,
      active_count: filled ? 2 : 0,
      read_count: filled ? 1 : 0,
      preview_issue_ids: position === 7 ? [10, 20] : position === 8 ? [30, 40] : [],
      updated_at: '2026-12-03T00:00:00Z',
    }
  })
}

it('pages and searches the whole saved collection beyond the bounded first summary page', async () => {
  const lists = thirteenLists()
  listResponder = () => ({ data: lists })
  const user = userEvent.setup()
  mount(<ReadingListIndexGallery />)

  expect(await screen.findByText('13 saved lists')).toBeVisible()
  expect(screen.queryByRole('link', { name: /Gotham Noir CBL/ })).not.toBeInTheDocument()
  expect(readerCalls()).toEqual([])
  // The first page has no preview covers, so no card batch is issued.
  expect(cardCalls()).toEqual([])

  await user.click(screen.getByRole('button', { name: 'Next' }))
  const gotham = await screen.findByRole('link', { name: /Gotham Noir CBL/ })
  expect(within(gotham).getByText('1 / 2 read')).toBeVisible()
  expect(within(gotham).getByRole('progressbar')).toHaveAttribute('aria-valuenow', '1')
  const hellboy = screen.getByRole('link', { name: /Hellboy Omnibus CBL/ })
  expect(within(hellboy).getByText('1 / 2 read')).toBeVisible()
  expect(screen.getByText('Showing 7–12 of 13')).toBeVisible()
  expect(readerCalls()).toEqual([])
  await waitFor(() => expect(cardCalls()).toHaveLength(1))
  expect(jsonBody<{ issue_ids: number[] }>(cardCalls()[0]!)).toEqual({ issue_ids: [10, 20, 30, 40] })

  const search = screen.getByLabelText('Search lists I follow')
  await user.type(search, 'hellboy')
  expect(await screen.findByText(/1 of 13 lists match/)).toBeVisible()
  expect(screen.queryByRole('link', { name: /Gotham Noir CBL/ })).not.toBeInTheDocument()
  expect(screen.getByRole('link', { name: /Hellboy Omnibus CBL/ })).toBeVisible()
  expect(screen.getByText('Showing 1–1 of 1')).toBeVisible()

  await user.click(screen.getByRole('button', { name: 'Clear search' }))
  expect(await screen.findByText('13 saved lists')).toBeVisible()
  expect(screen.queryByRole('link', { name: /Hellboy Omnibus CBL/ })).not.toBeInTheDocument()
  expect(screen.getAllByRole('link').filter((link) => link.getAttribute('href')?.match(/^\/reading-lists\/\d+$/))).toHaveLength(6)
})

it('offers a safely encoded Discover search when no followed list matches', async () => {
  listResponder = () => ({
    data: [{
      id: 7,
      name: 'Green Lantern Corps',
      description: null,
      mode: 'loose',
      issue_count: 0,
      updated_at: '2026-12-03T00:00:00Z',
    }],
  })
  const user = userEvent.setup()
  mount(<ReadingListIndexGallery />)
  const search = await screen.findByLabelText('Search lists I follow')
  await user.type(search, 'Green & Lantern #1')
  const link = await screen.findByRole('link', { name: 'Search Discover for ‘Green & Lantern #1’' })
  expect(link).toHaveAttribute('href', '/reading-lists?view=discover&q=Green+%26+Lantern+%231')
  expect(screen.getByRole('button', { name: 'Clear search' })).toBeVisible()
})

it('distinguishes an unavailable summary from an actual zero-read list', async () => {
  const lists: CustomCBLListItem[] = [
    {
      id: 7,
      name: 'Readable progress',
      description: null,
      mode: 'strict',
      issue_count: 2,
      active_count: 2,
      read_count: 1,
      updated_at: '2026-12-03T00:00:00Z',
    },
    // A response without summary fields must not claim zero reads.
    {
      id: 8,
      name: 'Unavailable progress',
      description: null,
      mode: 'loose',
      issue_count: 2,
      updated_at: '2026-12-03T00:00:00Z',
    },
    {
      id: 9,
      name: 'Genuine zero reads',
      description: null,
      mode: 'loose',
      issue_count: 1,
      active_count: 1,
      read_count: 0,
      updated_at: '2026-12-03T00:00:00Z',
    },
  ]
  listResponder = () => ({ data: lists })
  mount(<ReadingListIndexGallery />)

  const readable = await screen.findByRole('link', { name: /Readable progress/ })
  expect(within(readable).getByText('1 / 2 read')).toBeVisible()
  const unavailable = screen.getByRole('link', { name: /Unavailable progress/ })
  expect(within(unavailable).getByText('Progress unavailable')).toBeVisible()
  expect(within(unavailable).queryByRole('progressbar')).not.toBeInTheDocument()
  const zeroReads = screen.getByRole('link', { name: /Genuine zero reads/ })
  expect(within(zeroReads).getByText('0 / 1 read')).toBeVisible()
})

it('shows imported titles without confusing same-name runs or changing personal names', async () => {
  const raw = '[DC] [2021-2022] Supergirl_ Woman of Tomorrow by Tom King'
  const title = 'Supergirl: Woman of Tomorrow by Tom King'
  const personalNote = 'My reading plan for winter'
  const run: CustomCBLListItem = {
    id: 71, name: raw, catalog_name: raw, description: null, mode: 'strict',
    issue_count: 15, active_count: 15, read_count: 15, updated_at: '',
  }
  const lists: CustomCBLListItem[] = [
    run,
    { ...run, id: 72, issue_count: 106, active_count: 106, read_count: 0, mode: 'loose',
      description: 'Preserved from existing Reading Plan 20; owned issue references only.' },
    { ...run, id: 73, name: '[DC] My_List', catalog_name: null, description: personalNote },
  ]
  listResponder = () => ({ data: lists })
  mount(<ReadingListIndexGallery />)
  const links = await screen.findAllByRole('link', { name: /Supergirl:/ })
  expect(links.map((link) => link.getAttribute('href'))).toEqual(['/reading-lists/71', '/reading-lists/72'])
  for (const link of links) {
    expect(within(link).getByRole('heading', { name: title })).toBeVisible()
    expect(within(link).getByText('DC · 2021–2022')).toBeVisible()
  }
  expect(within(links[0]).getByText('15 / 15 read')).toBeVisible()
  expect(within(links[0]).getByText('Strict order')).toBeVisible()
  expect(within(links[1]).getByText('0 / 106 read')).toBeVisible()
  expect(within(links[1]).getByText('Loose order')).toBeVisible()
  expect(screen.getByRole('heading', { name: '[DC] My_List' })).toBeVisible()
  expect(screen.getByText(personalNote)).toBeVisible()
  expect(screen.queryByText(/Preserved from existing Reading Plan/)).not.toBeInTheDocument()
  expect(screen.queryByText('Saved Reading List')).not.toBeInTheDocument()
  expect(screen.queryByRole('heading', { name: 'Saved Reading Lists' })).not.toBeInTheDocument()

  const user = userEvent.setup()
  const search = screen.getByRole('searchbox')
  for (const needle of ['Supergirl_', 'Supergirl:']) {
    await user.clear(search)
    await user.type(search, needle)
    expect(screen.getAllByRole('link', { name: /Supergirl:/ })).toHaveLength(2)
    expect(screen.queryByText('[DC] My_List')).not.toBeInTheDocument()
  }
  expect(run.name).toBe(raw)
  expect(readerCalls()).toHaveLength(0)
})

it('uses the sanitized fallback for path, custom-cbl: and tags-only catalog names', async () => {
  const lists: CustomCBLListItem[] = [
    {
      id: 81, name: 'custom-cbl:42', catalog_name: 'custom-cbl:42', description: null, mode: 'strict',
      issue_count: 1, active_count: 1, read_count: 0, updated_at: '',
    },
    {
      id: 82, name: '/mnt/bigdata/CBL-ReadingLists/Alpha Flight.cbl',
      catalog_name: '/mnt/bigdata/CBL-ReadingLists/Alpha Flight.cbl', description: null,
      mode: 'loose', issue_count: 1, active_count: 1, read_count: 0, updated_at: '',
    },
    {
      id: 83, name: '[DC]', catalog_name: '[DC]', description: null, mode: 'loose',
      issue_count: 1, active_count: 1, read_count: 0, updated_at: '',
    },
  ]
  listResponder = () => ({ data: lists })
  mount(<ReadingListIndexGallery />)

  expect(await screen.findByRole('heading', { name: 'Custom Reading List' })).toBeVisible()
  expect(screen.getByRole('heading', { name: 'Alpha Flight' })).toBeVisible()
  expect(screen.getByRole('heading', { name: 'Reading List' })).toBeVisible()
  expect(screen.queryByText(/custom-cbl:/)).not.toBeInTheDocument()
  expect(screen.queryByText(/\/mnt\//)).not.toBeInTheDocument()
  expect(screen.queryByText('[DC]')).not.toBeInTheDocument()
  expect(screen.queryByText('DC')).not.toBeInTheDocument()
})

it('uses the catalog display rule for the transit map heading on the list detail page', () => {
  const raw = '[DC] [2021-2022] Supergirl_ Woman of Tomorrow by Tom King'
  const title = 'Supergirl: Woman of Tomorrow by Tom King'
  mount(
    <ReadingListTransitMap
      view={reader({ name: raw, catalog_name: raw, entries: [entry(10, 1)] })}
      cardsByIssue={new Map()}
      selectedIssueId={null}
      onSelectIssue={() => {}}
    />,
  )
  const map = screen.getByRole('region', { name: `Nearby stops for ${title}` })
  expect(within(map).getByRole('heading', { name: title })).toBeVisible()
  expect(within(map).getByText(/DC · 2021–2022/)).toBeVisible()
  expect(within(map).queryByText(/\[DC\]/)).not.toBeInTheDocument()
  expect(within(map).queryByText(/Supergirl_/)).not.toBeInTheDocument()
})

it('keeps a personal list name verbatim in the transit map heading', () => {
  mount(
    <ReadingListTransitMap
      view={reader({ name: '[DC] My_List', catalog_name: null, entries: [entry(10, 1)] })}
      cardsByIssue={new Map()}
      selectedIssueId={null}
      onSelectIssue={() => {}}
    />,
  )
  expect(screen.getByRole('region', { name: 'Nearby stops for [DC] My_List' })).toBeVisible()
  expect(screen.getByRole('heading', { name: '[DC] My_List' })).toBeVisible()
})

it('carries the catalog title into the detail heading without rewriting a personal rename', () => {
  const raw = '[DC] [2021-2022] Supergirl_ Woman of Tomorrow by Tom King'
  mount(<ReadingListHero view={reader({ name: raw, catalog_name: raw })} cardsByIssue={new Map()} />)
  expect(screen.getByRole('heading', { name: 'Supergirl: Woman of Tomorrow by Tom King' })).toBeVisible()
  cleanup()
  mount(<ReadingListHero view={reader({ name: '[DC] My_List', catalog_name: null })} cardsByIssue={new Map()} />)
  expect(screen.getByRole('heading', { name: '[DC] My_List' })).toBeVisible()
})
