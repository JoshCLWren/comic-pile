import { render, screen, waitFor, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import type { AxiosAdapter } from 'axios'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { CblComicFinder, CblReadingListFinder } from '../components/CblSourceFinder'
import api from '../services/api'
import { issueCardsApi } from '../services/issueCardsApi'
import {
  installNetworkLedger,
  type LedgerResponse,
  type NetworkLedger,
} from '../test/network-budget/requestLedger'
import type {
  CBLComicvineOccurrence,
  CBLReadingListCandidatesResponse,
  CBLSourceComparisonMatch,
} from '../services/api-cbl-sources'

const IDENTITY = '/api/v2/comicvine/issues/5/identity'
const COMPARE = '/api/v2/cblSources:compare'
const OCCURRENCES = '/api/v2/cblOccurrences'
const LIST_CANDIDATES = '/api/v2/reading-lists/9/cblCandidates'
const originalAdapter = api.defaults.adapter

let ledger: NetworkLedger
let identityReply: LedgerResponse
let listCandidatesReply: LedgerResponse
let occurrencesReply: LedgerResponse
/** Comic Vine ids each compare request sent. */
let comparedIds: string[][]

/** Paths requested, without the CSRF bootstrap the real client adds before writes. */
function requested(path: string): number {
  return ledger.requests().filter((request) => request.path === path).length
}

/** The Reading List candidates wire shape names its candidate count `total`. */
function readingListWire(response: CBLReadingListCandidatesResponse): LedgerResponse {
  const { candidates_total: total, ...rest } = response
  return { data: { ...rest, total } }
}

const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards')

function candidate(
  overrides: Partial<CBLSourceComparisonMatch> = {},
): CBLSourceComparisonMatch {
  return {
    list_id: 7,
    list_name: 'Ultimate Reading Order',
    source_path: 'Marvel/Ultimate.cbl',
    source_repository: 'JoshCLWren/CBL-ReadingLists',
    source_ref: 'JoshCLWren/CBL-ReadingLists:Marvel/Ultimate.cbl',
    revision_sha: 'abcdef1234567890',
    declared_issue_count: 3,
    entries_total: 3,
    distinct_source_issues: 3,
    matched_input_count: 1,
    input_total: 1,
    matched_occurrence_count: 1,
    duplicate_match_count: 0,
    source_only_issue_count: 2,
    input_coverage_percentage: 100,
    source_coverage_percentage: 33,
    order_status: 'not_comparable',
    order_pair_count: 0,
    order_disagreement_count: 0,
    matched_input_ids: ['4000-1'],
    missing_input_ids: [],
    score: 70,
    ...overrides,
  }
}

function occurrence(
  overrides: Partial<CBLComicvineOccurrence> = {},
): CBLComicvineOccurrence {
  return {
    list_id: 7,
    list_name: 'Ultimate Reading Order',
    source_path: 'Marvel/Ultimate.cbl',
    source_repository: 'JoshCLWren/CBL-ReadingLists',
    source_ref: 'JoshCLWren/CBL-ReadingLists:Marvel/Ultimate.cbl',
    revision_sha: 'abcdef1234567890',
    position: 1,
    series_name: 'Ultimate Spider-Man',
    issue_number: '1',
    volume_year: null,
    publication_year: null,
    comicvine_issue_id: '4000-1',
    comicvine_volume_id: null,
    ...overrides,
  }
}

function identityResponse(confirmedIds: string[]) {
  return {
    issue_id: 5,
    thread_id: 3,
    thread_title: 'Ultimate Spider-Man',
    has_confirmed_identity: confirmedIds.length > 0,
    comicvine_issue_id: confirmedIds.length === 1 ? confirmedIds[0] : null,
    confirmed_mappings: confirmedIds.map((comicvineId, index) => ({
      external_identity_id: index + 1,
      provider: 'comicvine',
      comicvine_id: comicvineId,
      status: 'confirmed',
      confidence: null,
      evidence_source: 'e2e-fixture',
      created_at: null,
    })),
    candidate_mappings: [],
    has_unresolved: false,
  }
}

function readingListResponse(
  overrides: Partial<CBLReadingListCandidatesResponse> = {},
): CBLReadingListCandidatesResponse {
  return {
    list_id: 9,
    list_name: 'My Reading List',
    input_entry_count: 3,
    input_confirmed_total: 1,
    input_missing_count: 1,
    input_conflict_count: 1,
    input_ids: ['4000-1'],
    entries: [],
    candidates_total: 1,
    candidates: [candidate()],
    ...overrides,
  }
}

function renderFinder(node: React.ReactNode) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter>{node}</MemoryRouter>
    </QueryClientProvider>,
  )
}

beforeEach(() => {
  vi.resetAllMocks()
  fetchCards.mockResolvedValue([])
  comparedIds = []
  identityReply = { data: identityResponse([]) }
  listCandidatesReply = readingListWire(readingListResponse())
  const compareReply = { data: {
    comicvine_issue_ids: ['4000-1'],
    input_total: 1,
    candidates_total: 2,
    candidates: [candidate(), candidate({ list_id: 8, list_name: 'New Marvel Order' })],
  } }
  occurrencesReply = { data: {
    comicvine_issue_id: '4000-1',
    occurrences_total: 2,
    lists_total: 2,
    occurrences_offset: 0,
    occurrences_limit: 50,
    occurrences: [
      occurrence(),
      occurrence({ list_id: 8, list_name: 'New Marvel Order', position: 4 }),
    ],
  } }
  ledger = installNetworkLedger(api, {
    handlers: {
      [`GET ${IDENTITY}`]: () => identityReply,
      [`POST ${COMPARE}`]: () => compareReply,
      [`GET ${OCCURRENCES}`]: () => occurrencesReply,
      [`GET ${LIST_CANDIDATES}`]: () => listCandidatesReply,
    },
  })
  // SAFETY: the ledger installs an axios adapter on the client it is given.
  const ledgerAdapter = api.defaults.adapter as AxiosAdapter
  api.defaults.adapter = (config) => {
    if (config.method === 'post' && config.url === '/v2/cblSources:compare') {
      // SAFETY: the compare client always posts a { comicvine_issue_ids } body.
      comparedIds.push((JSON.parse(String(config.data)) as { comicvine_issue_ids: string[] }).comicvine_issue_ids)
    }
    return ledgerAdapter(config)
  }
})

afterEach(() => {
  expect(ledger.unhandled().filter((request) => request !== 'GET /api/v2/auth/csrf')).toEqual([])
  api.defaults.adapter = originalAdapter
})

describe('CblComicFinder', () => {
  it('shows exact owned issue cover/read/rate/map in source finder without a collapsed-row request', async () => {
    identityReply = { data: identityResponse(['4000-1']) }
    fetchCards.mockResolvedValue([{
      issue_id: 5,
      thread_id: 3,
      thread_title: 'Ultimate Spider-Man',
      issue_number: '1',
      status: 'unread',
      rating: null,
      mapping_state: 'confirmed',
      has_confirmed_identity: true,
      comicvine_issue_id: '4000-1',
      cover_image_url: 'https://comicvine.gamespot.com/a/ultimate-spider-man-1.jpg',
    }])
    renderFinder(
      <CblComicFinder
        issueId={5}
        comicLabel="Ultimate Spider-Man #1"
        backTo="/thread/3"
        backLabel="Series"
        testIdPrefix="cbl-comic"
      />,
    )
    expect(fetchCards).not.toHaveBeenCalled()
    await userEvent.click(screen.getByTestId('cbl-comic-open'))
    const actions = await screen.findByTestId('cbl-comic-owned-issue-actions')
    const trigger = within(actions).getByRole('button', {
      name: 'Reading and ComicVine match actions for Ultimate Spider-Man #1',
    })
    expect(within(trigger).getByRole('img')).toHaveAttribute(
      'src', 'https://comicvine.gamespot.com/a/ultimate-spider-man-1.jpg',
    )
    await userEvent.click(trigger)
    expect(within(actions).getByTestId('comic-issue-card')).toHaveAttribute(
      'aria-label', 'Issue Ultimate Spider-Man #1',
    )
    expect(fetchCards).toHaveBeenCalledExactlyOnceWith([5])
  })

  it('lists every CBL source that holds the comic’s confirmed Comic Vine issue', async () => {
    const user = userEvent.setup()
    identityReply = { data: identityResponse(['4000-1']) }

    renderFinder(
      <CblComicFinder
        issueId={5}
        comicLabel="Ultimate Spider-Man #1"
        backTo="/thread/3"
        backLabel="Series"
        testIdPrefix="cbl-comic"
      />,
    )
    await user.click(screen.getByRole('button', { name: 'Find shared reading lists' }))

    await waitFor(() => {
      expect(screen.getByTestId('cbl-comic-7')).toBeInTheDocument()
    })
    expect(screen.getByTestId('cbl-comic-8')).toBeInTheDocument()
    expect(comparedIds).toEqual([['4000-1']])
    expect(ledger.requests().find((request) => request.path === OCCURRENCES)?.query.filter).toEqual(['comicvine_issue_id:4000-1'])
    expect(screen.getByTestId('cbl-comic-occurrences')).toHaveTextContent(
      'This issue appears in 2 positions across 2 shared reading lists.',
    )
    expect(screen.getByTestId('cbl-comic-occurrence-7')).toHaveTextContent('position 1')
  })

  it('uses a plain source label when occurrence names are metadata tags or raw paths', async () => {
    const user = userEvent.setup()
    identityReply = { data: identityResponse(['4000-1']) }
    occurrencesReply = { data: {
      comicvine_issue_id: '4000-1',
      occurrences_total: 2,
      lists_total: 2,
      occurrences_offset: 0,
      occurrences_limit: 50,
      occurrences: [
        occurrence({ list_id: 7, list_name: '[Marvel].cbl', source_path: '' }),
        occurrence({
          list_id: 8,
          list_name: '/mnt/bigdata/CBL-ReadingLists',
          source_path: '/mnt/bigdata/CBL-ReadingLists',
          position: 4,
        }),
      ],
    } }

    renderFinder(
      <CblComicFinder
        issueId={5}
        comicLabel="Ultimate Spider-Man #1"
        backTo="/thread/3"
        backLabel="Series"
        testIdPrefix="cbl-comic"
      />,
    )
    await user.click(screen.getByTestId('cbl-comic-open'))

    const section = await screen.findByTestId('cbl-comic-occurrences')
    const first = await within(section).findByTestId('cbl-comic-occurrence-7')
    const second = await within(section).findByTestId('cbl-comic-occurrence-8')
    for (const row of [first, second]) {
      expect(row).toHaveTextContent('Shared reading list')
      expect(row).not.toHaveTextContent('[Marvel]')
      expect(row).not.toHaveTextContent('.cbl')
      expect(row).not.toHaveTextContent('/mnt/bigdata')
      expect(row).not.toHaveTextContent('CBL-ReadingLists')
    }
  })

  it('links each candidate to its source detail', async () => {
    const user = userEvent.setup()
    identityReply = { data: identityResponse(['4000-1']) }

    renderFinder(
      <CblComicFinder
        issueId={5}
        comicLabel="Ultimate Spider-Man #1"
        backTo="/thread/3"
        backLabel="Series"
        testIdPrefix="cbl-comic"
      />,
    )
    await user.click(screen.getByTestId('cbl-comic-open'))

    const firstCandidate = await screen.findByTestId('cbl-comic-7')
    const sourceLink = within(firstCandidate).getByRole('link', { name: /View source list/ })
    expect(sourceLink).toHaveAttribute('href', '/cbl-sources?list=7')
  })

  it('reports the identity gap instead of claiming that no CBL holds the comic', async () => {
    const user = userEvent.setup()
    identityReply = { data: identityResponse([]) }

    renderFinder(
      <CblComicFinder
        issueId={5}
        comicLabel="Ultimate Spider-Man #1"
        backTo="/thread/3"
        backLabel="Series"
        testIdPrefix="cbl-comic"
      />,
    )
    await user.click(screen.getByTestId('cbl-comic-open'))

    const gap = await screen.findByTestId('cbl-comic-identity-gap')
    expect(gap).toHaveTextContent(
      'ComicPile has no confirmed ComicVine match for Ultimate Spider-Man #1',
    )
    expect(requested(COMPARE)).toBe(0)
    expect(
      screen.queryByText("No shared reading list contains an issue with this comic's confirmed ComicVine ID."),
    ).not.toBeInTheDocument()
  })

  it('reports conflicting confirmed identities instead of guessing one', async () => {
    const user = userEvent.setup()
    identityReply = { data: identityResponse(['4000-1', '4000-2']) }

    renderFinder(
      <CblComicFinder
        issueId={5}
        comicLabel="Ultimate Spider-Man #1"
        backTo="/thread/3"
        backLabel="Series"
        testIdPrefix="cbl-comic"
      />,
    )
    await user.click(screen.getByTestId('cbl-comic-open'))

    expect(await screen.findByTestId('cbl-comic-identity-conflict')).toHaveTextContent(
      '2 conflicting confirmed ComicVine matches',
    )
    expect(screen.getByTestId('cbl-comic-identity-conflict')).toHaveTextContent(
      'Fix the ComicVine match before searching shared reading lists.',
    )
    expect(requested(COMPARE)).toBe(0)
  })
})

describe('CblReadingListFinder', () => {
  it('measures coverage from the confirmed comics only', async () => {
    const user = userEvent.setup()
    listCandidatesReply = readingListWire(readingListResponse())

    renderFinder(
      <CblReadingListFinder
        listId={9}
        listName="My Reading List"
        backTo="/reading-lists/4"
        backLabel="Reading Plans"
        testIdPrefix="cbl-reading-list"
      />,
    )
    await user.click(screen.getByRole('button', { name: 'Find shared reading lists' }))

    await waitFor(() => {
      expect(screen.getByTestId('cbl-reading-list-7')).toBeInTheDocument()
    })
    expect(requested(LIST_CANDIDATES)).toBe(1)
    // One of three entries is confirmed, so coverage is measured against one.
    expect(screen.getByText('Coverage: 1 of 1 comics (100%)')).toBeInTheDocument()
    expect(screen.getByTestId('cbl-reading-list-gap-summary')).toHaveTextContent(
      'Coverage uses the 1 confirmed ComicVine issue',
    )
    expect(screen.getByTestId('cbl-reading-list-gap-summary')).toHaveTextContent(
      '1 entry has no confirmed ComicVine match and 1 entry has conflicting matches.',
    )
  })

  it('shows the identity gaps instead of a no-match message when nothing is confirmed', async () => {
    const user = userEvent.setup()
    listCandidatesReply = readingListWire(
      readingListResponse({
        input_confirmed_total: 0,
        input_missing_count: 2,
        input_conflict_count: 1,
        input_ids: [],
        candidates: [],
        candidates_total: 0,
      }),
    )

    renderFinder(
      <CblReadingListFinder
        listId={9}
        listName="My Reading List"
        backTo="/reading-lists/4"
        backLabel="Reading Plans"
        testIdPrefix="cbl-reading-list"
      />,
    )
    await user.click(screen.getByTestId('cbl-reading-list-open'))

    const gaps = await screen.findByTestId('cbl-reading-list-identity-gaps')
    expect(gaps).toHaveTextContent("None of My Reading List's 3 entries has exactly one")
    expect(gaps).toHaveTextContent('confirmed ComicVine match (2 missing, 1 conflicting)')
    expect(
      screen.queryByText("No shared reading list covers this list's confirmed comics."),
    ).not.toBeInTheDocument()
  })

  it('links each candidate source to its source detail', async () => {
    const user = userEvent.setup()
    listCandidatesReply = readingListWire(readingListResponse())

    renderFinder(
      <CblReadingListFinder
        listId={9}
        listName="My Reading List"
        backTo="/reading-lists/4"
        backLabel="Reading Plans"
        testIdPrefix="cbl-reading-list"
      />,
    )
    await user.click(screen.getByTestId('cbl-reading-list-open'))

    const candidateRow = await screen.findByTestId('cbl-reading-list-7')
    const sourceLink = within(candidateRow).getByRole('link', { name: /View source list/ })
    expect(sourceLink).toHaveAttribute('href', '/cbl-sources?list=7')
  })
})
