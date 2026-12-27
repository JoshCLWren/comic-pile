import { cleanup, render, screen, fireEvent, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, Route, Routes, useLocation, useNavigate, useSearchParams } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import CreatorsPage from '../pages/CreatorsPage'
import CreatorComparisonPage from '../pages/CreatorComparisonPage'
import type { CreatorListItem, CreatorListResponse } from '../services/api-creators'
import type { CreatorComparisonItem } from '../types/index'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'

type ListResponder = (params: { offset: number }) => LedgerResponse | Promise<LedgerResponse>
type ComparisonResponder = (keys: string[]) => LedgerResponse | Promise<LedgerResponse>

let transport: ReadingListTransport
let listResponder: ListResponder
let comparisonResponder: ComparisonResponder

function listCalls() { return transport.calls('GET /api/v2/creators') }

function listPage(
  items: CreatorListItem[],
  total: number,
  coverage: CreatorListResponse['coverage'] = COMPLETE_COVERAGE,
  offset = 0,
): CreatorListResponse {
  return { items, total, offset, limit: 20, coverage }
}

/** Serve a creators-list fixture state at the wire (standard ready states). */
function serveList(partial: {
  items?: CreatorListItem[]
  total?: number
  coverage?: CreatorListResponse['coverage']
} = {}) {
  const items = partial.items ?? []
  const total = partial.total ?? 0
  const coverage = partial.coverage ?? COMPLETE_COVERAGE
  listResponder = ({ offset }) => ({ data: listPage(items, total, coverage, offset) })
}

const COMPLETE_COVERAGE = {
  rated_issues_total: 2,
  rated_issues_with_creator_metadata: 2,
  ratings_complete: true,
  read_unrated_issues_total: 0,
  read_unrated_issues_with_creator_metadata: 0,
  read_unrated_complete: true,
  unread_issues_total: 0,
  unread_issues_with_creator_metadata: 0,
  upcoming_complete: true,
}

function makeItem(overrides: Partial<CreatorListItem> & { canonical_creator_key: string }): CreatorListItem {
  return {
    display_name: 'A Creator',
    normalized_roles: ['writer'],
    average_rating: 4.5,
    ratings_count: 2,
    ...overrides,
  }
}

function CompareProbe() {
  const [params] = useSearchParams()
  return <div>Compare page: {params.get('keys')}</div>
}

/** Surfaces the live URL so tests can assert the durable `keys` contract. */
function LocationProbe() {
  const location = useLocation()
  return <div data-testid="location-search">{location.search}</div>
}

/** Browser-style history controls unavailable inside a MemoryRouter. */
function HistoryControls() {
  const navigate = useNavigate()
  return (
    <div>
      <button type="button" onClick={() => navigate(-1)}>
        history back
      </button>
      <button type="button" onClick={() => navigate(1)}>
        history forward
      </button>
    </div>
  )
}

function currentKeysParam(): string | null {
  const search = screen.getByTestId('location-search').textContent ?? ''
  return new URLSearchParams(search).get('keys')
}

function makeComparisonItem(key: string, displayName: string): CreatorComparisonItem {
  return {
    canonical_creator_key: key,
    display_name: displayName,
    normalized_roles: ['writer'],
    average_rating: 4.5,
    median_rating: 4.5,
    ratings_count: 4,
    rating_distribution: { '5': 4 },
    top_rating_rate: 1,
    role_stats: [],
    strongest_series: [],
    min_rated_issues_per_series: 5,
    unread_upcoming_count: 0,
    read_unrated_count: 0,
    unread_issue_refs: [],
    read_unrated_issue_refs: [],
    max_issue_refs_per_group: 5,
    insufficient_data: false,
  }
}

function comparisonFor(keys: string[]) {
  const displayNames = new Map(
    [BRIAN, STEVE, FIONA].map((item) => [item.canonical_creator_key, item.display_name]),
  )
  return {
    comparisons: Object.fromEntries(
      keys.map((key) => [key, makeComparisonItem(key, displayNames.get(key) ?? key)]),
    ),
    coverage: COMPLETE_COVERAGE,
    insufficient_data_keys: [],
  }
}

function renderPage(
  extraRoutes?: { path: string; element: React.ReactNode }[],
  initialEntry = '/creators',
) {
  return render(
    <MemoryRouter initialEntries={[initialEntry]}>
      <LocationProbe />
      <HistoryControls />
      <Routes>
        <Route path="/creators" element={<CreatorsPage />} />
        {extraRoutes?.map((route) => (
          <Route key={route.path} path={route.path} element={route.element} />
        ))}
      </Routes>
    </MemoryRouter>,
  )
}

/** The two creators used by the selection round-trip tests. */
const BRIAN = makeItem({ canonical_creator_key: 'creator:7', display_name: 'Brian K. Vaughan' })
const STEVE = makeItem({ canonical_creator_key: 'creator:12', display_name: 'Steve McNiven' })
const FIONA = makeItem({ canonical_creator_key: 'creator:13', display_name: 'Fiona Staples' })

function selectionState() {
  serveList({ items: [BRIAN, STEVE, FIONA], total: 3 })
}

beforeEach(() => {
  listResponder = () => ({ data: listPage([], 0) })
  comparisonResponder = (keys) => ({ data: comparisonFor(keys) })
  const handlers: HandlerMap = {
    'GET /api/v2/creators': (request) => listResponder({ offset: Number(request.query.offset?.[0] ?? 0) }),
    'GET /api/v2/creators/compare': (request) => {
      const keys = (request.query.keys?.[0] ?? '').split(',').filter(Boolean)
      return comparisonResponder(keys)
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

describe('CreatorsPage', () => {
  it('renders a loading state while the first page is pending', async () => {
    listResponder = () => new Promise<LedgerResponse>(() => {})

    renderPage()

    expect(await screen.findByLabelText('Loading creators')).toBeInTheDocument()
  })

  it('renders a recoverable error state that is distinct from an empty state', async () => {
    let attempts = 0
    listResponder = () => {
      attempts += 1
      if (attempts === 1) throw new Error('boom')
      return { data: listPage([], 0) }
    }

    renderPage()

    expect(await screen.findByRole('alert')).toHaveTextContent('Could not load your creators')
    fireEvent.click(await screen.findByRole('button', { name: 'Try again' }))
    await waitFor(() => expect(listCalls()).toHaveLength(2))
  })

  it('explains an empty library instead of rendering an empty grid', async () => {
    serveList()

    renderPage()

    expect(
      await screen.findByText('No rated creators yet. Rating an issue adds its creators here.'),
    ).toBeInTheDocument()
    expect(screen.queryByRole('list')).not.toBeInTheDocument()
  })

  it('distinguishes an empty search result from an empty library', async () => {
    serveList()

    renderPage()

    fireEvent.change(await screen.findByLabelText('Search creators by name'), {
      target: { value: 'Nobody' },
    })

    await waitFor(() =>
      expect(screen.getByText('No creators match “Nobody”.')).toBeInTheDocument(),
    )
  })

  it('renders personal name, roles, rating count, and average for every row', async () => {
    serveList({
        items: [
          makeItem({
            canonical_creator_key: 'creator:7',
            display_name: 'Brian K. Vaughan',
            normalized_roles: ['writer', 'editor'],
            average_rating: 4.5,
            ratings_count: 7,
          }),
          makeItem({
            canonical_creator_key: 'creator:12',
            display_name: 'Steve McNiven',
            normalized_roles: ['artist'],
            average_rating: null,
            ratings_count: 1,
          }),
        ],
        total: 2,
      })

    renderPage()

    expect(await screen.findByText('Brian K. Vaughan')).toBeInTheDocument()
    expect(screen.getByText('writer, editor')).toBeInTheDocument()
    expect(screen.getByText('7 rated issues')).toBeInTheDocument()
    expect(screen.getByText('4.5★')).toBeInTheDocument()
    expect(screen.getByText('Steve McNiven')).toBeInTheDocument()
    expect(screen.getByText('1 rated issue')).toBeInTheDocument()
    expect(screen.getByText('unrated')).toBeInTheDocument()
    expect(screen.getByText('Showing 2 of 2 creators')).toBeInTheDocument()
  })

  it('keeps two distinct canonical creators with the same display name as separate rows', async () => {
    serveList({
        items: [
          makeItem({ canonical_creator_key: 'creator:7', display_name: 'Alex Kim' }),
          makeItem({ canonical_creator_key: 'creator:9', display_name: 'Alex Kim' }),
        ],
        total: 2,
      })

    renderPage()

    const links = await screen.findAllByRole('link', { name: /Alex Kim/ })
    expect(links).toHaveLength(2)
    expect(links[0]).toHaveAttribute('href', '/creators/creator%3A7')
    expect(links[1]).toHaveAttribute('href', '/creators/creator%3A9')
  })

  it('links a row to the existing creator detail route for its canonical key', async () => {
    serveList({
        items: [makeItem({ canonical_creator_key: 'creator:7', display_name: 'Brian K. Vaughan' })],
        total: 1,
      })

    renderPage([{ path: '/creators/:creatorKey', element: <div>Creator detail</div> }])

    const link = await screen.findByRole('link', { name: /Brian K. Vaughan/ })
    expect(link).toHaveAttribute('href', '/creators/creator%3A7')

    fireEvent.click(link)
    expect(screen.getByText('Creator detail')).toBeInTheDocument()
  })

  it('never links a row whose key is not a canonical creator identity', async () => {
    serveList({
        items: [makeItem({ canonical_creator_key: 'Alex Kim', display_name: 'Alex Kim' })],
        total: 1,
      })

    renderPage()

    expect(screen.queryByRole('link')).not.toBeInTheDocument()
    expect(await screen.findByText('Alex Kim')).toBeInTheDocument()
  })

  it('requests the server-side ordering instead of sorting client-side', async () => {
    renderPage()

    const user = userEvent.setup()
    await user.selectOptions(screen.getByLabelText('Sort'), 'ratings_count')
    await waitFor(() => expect(listCalls()).toHaveLength(2))
    await user.selectOptions(screen.getByLabelText('Sort'), 'average_rating')
    await waitFor(() => expect(listCalls()).toHaveLength(3))
    await user.selectOptions(screen.getByLabelText('Sort'), 'name')

    // Returning to 'name' hits the cached first page (5-minute staleTime),
    // so the wire sees three fetches for four selections.
    await waitFor(() =>
      expect(listCalls().map((c) => c.query.sort?.[0])).toEqual([
        'name',
        'ratings_count',
        'average_rating',
      ]),
    )
  })

  it('keeps the current ordering when the select reports an unknown value', async () => {
    renderPage()

    fireEvent.change(await screen.findByLabelText('Sort'), { target: { value: 'not_a_sort' } })

    await waitFor(() => expect(listCalls().length).toBeGreaterThan(0))
    expect(listCalls().map((c) => c.query.sort?.[0])).toEqual(['name'])
  })

  it('passes a trimmed name search through to the bounded discovery contract', async () => {
    renderPage()

    fireEvent.change(await screen.findByLabelText('Search creators by name'), {
      target: { value: '  vaughan  ' },
    })

    await waitFor(() =>
      expect(listCalls().at(-1)?.query.search?.[0]).toBe('vaughan'),
    )
    expect({
      search: listCalls().at(-1)?.query.search?.[0],
      sort: listCalls().at(-1)?.query.sort?.[0],
    }).toEqual({ search: 'vaughan', sort: 'name' })
  })

  it('appends another page through load more without hiding loaded rows', async () => {
    listResponder = ({ offset }) => ({
      data: listPage(
        [makeItem({
          canonical_creator_key: offset === 0 ? 'creator:7' : 'creator:12',
          display_name: offset === 0 ? 'Brian K. Vaughan' : 'Steve McNiven',
        })],
        40,
        COMPLETE_COVERAGE,
        offset,
      ),
    })

    renderPage()

    expect(await screen.findByText('Showing 1 of 40 creators')).toBeInTheDocument()
    fireEvent.click(await screen.findByRole('button', { name: 'Load more' }))
    await waitFor(() => expect(listCalls()).toHaveLength(2))
    expect(screen.getByText('Brian K. Vaughan')).toBeInTheDocument()
    expect(await screen.findByText('Steve McNiven')).toBeInTheDocument()
  })

  it('shows a busy load-more control while the next page loads', async () => {
    let attempts = 0
    listResponder = ({ offset }) => {
      attempts += 1
      if (attempts === 1) {
        return { data: listPage([makeItem({ canonical_creator_key: 'creator:7' })], 40, COMPLETE_COVERAGE, offset) }
      }
      return new Promise<LedgerResponse>(() => {})
    }

    renderPage()
    await screen.findByText('A Creator')
    fireEvent.click(await screen.findByRole('button', { name: 'Load more' }))

    const button = await screen.findByRole('button', { name: 'Loading more…' })
    expect(button).toBeDisabled()
  })

  it('hides load more when the last page is reached', async () => {
    serveList({
        items: [makeItem({ canonical_creator_key: 'creator:7' })],
        total: 1,
      })

    renderPage()

    expect(screen.queryByRole('button', { name: 'Load more' })).not.toBeInTheDocument()
  })

  it('keeps loaded rows and explains a failed additional page', async () => {
    let attempts = 0
    listResponder = ({ offset }) => {
      attempts += 1
      if (attempts === 1) {
        return {
          data: listPage(
            [makeItem({ canonical_creator_key: 'creator:7', display_name: 'Brian K. Vaughan' })],
            40,
            COMPLETE_COVERAGE,
            offset,
          ),
        }
      }
      throw new Error('boom')
    }

    renderPage()
    expect(await screen.findByText('Brian K. Vaughan')).toBeInTheDocument()

    fireEvent.click(await screen.findByRole('button', { name: 'Load more' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Could not load more creators')
    expect(screen.getByText('Brian K. Vaughan')).toBeInTheDocument()
  })

  it('preserves the partial-coverage signal instead of claiming an exhaustive list', async () => {
    serveList({
        coverage: { ...COMPLETE_COVERAGE, ratings_complete: false },
        items: [makeItem({ canonical_creator_key: 'creator:7' })],
        total: 1,
      })

    renderPage()

    expect(await screen.findByRole('note')).toHaveTextContent(
      'This list is incomplete because some rated issues are still missing creator info',
    )
  })

  it('does not show a coverage caveat when metadata coverage is complete', async () => {
    serveList({ items: [makeItem({ canonical_creator_key: 'creator:7' })], total: 1 })

    renderPage()

    expect(screen.queryByRole('note')).not.toBeInTheDocument()
  })

  it('selects creators for comparison and opens the bounded compare route', async () => {
    serveList({
        items: [
          makeItem({ canonical_creator_key: 'creator:7', display_name: 'Brian K. Vaughan' }),
          makeItem({ canonical_creator_key: 'creator:12', display_name: 'Steve McNiven' }),
        ],
        total: 2,
      })

    renderPage([{ path: '/creators/compare', element: <CompareProbe /> }])

    expect(screen.queryByRole('button', { name: 'Compare' })).not.toBeInTheDocument()

    fireEvent.click(await screen.findByLabelText('Select Brian K. Vaughan for comparison'))
    expect(screen.getByText('1 of 4 selected for comparison')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Compare' })).not.toBeInTheDocument()

    fireEvent.click(screen.getByLabelText('Select Steve McNiven for comparison'))
    expect(screen.getByText('2 of 4 selected for comparison')).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Compare' }))
    expect(screen.getByText(/Compare page/)).toHaveTextContent('creator:7,creator:12')
  })

  it('clears the comparison selection without losing loaded rows', async () => {
    serveList({
        items: [
          makeItem({ canonical_creator_key: 'creator:7', display_name: 'Brian K. Vaughan' }),
          makeItem({ canonical_creator_key: 'creator:12', display_name: 'Steve McNiven' }),
        ],
        total: 2,
      })

    renderPage()

    fireEvent.click(await screen.findByLabelText('Select Brian K. Vaughan for comparison'))
    fireEvent.click(screen.getByLabelText('Select Steve McNiven for comparison'))
    expect(screen.getByText('2 of 4 selected for comparison')).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Clear selection' }))

    expect(screen.queryByText(/selected for comparison/)).not.toBeInTheDocument()
    expect(screen.getByText('Brian K. Vaughan')).toBeInTheDocument()
    expect(screen.getByText('Steve McNiven')).toBeInTheDocument()
  })

  it('caps comparison selection at four creators', async () => {
    serveList({
        items: [1, 2, 3, 4, 5].map((id) =>
          makeItem({ canonical_creator_key: `creator:${id}`, display_name: `Creator ${id}` }),
        ),
        total: 5,
      })

    renderPage()

    for (const id of [1, 2, 3, 4]) {
      fireEvent.click(await screen.findByLabelText(`Select Creator ${id} for comparison`))
    }

    expect(screen.getByText('4 of 4 selected for comparison')).toBeInTheDocument()
    expect(screen.getByLabelText('Select Creator 5 for comparison')).toBeDisabled()

    fireEvent.click(screen.getByLabelText('Select Creator 1 for comparison'))

    expect(screen.getByText('3 of 4 selected for comparison')).toBeInTheDocument()
    expect(screen.getByLabelText('Select Creator 5 for comparison')).not.toBeDisabled()
  })
})

describe('CreatorsPage minimum-rated-sample control', () => {
  it('passes the selected minimum sample through to the bounded contract', async () => {
    renderPage()

    const user = userEvent.setup()
    await user.selectOptions(screen.getByLabelText('Minimum rated'), '5')
    await waitFor(() =>
      expect(listCalls().some((c) => c.query.min_ratings?.[0] === '5')).toBe(true),
    )
    await user.selectOptions(screen.getByLabelText('Minimum rated'), '0')

    expect([...new Set(listCalls().map((c) => c.query.min_ratings?.[0]))]).toEqual([undefined, '5'])
  })

  it('offers the bounded choices Any/3+/5+/10+/25+', async () => {
    renderPage()

    // SAFETY: getByLabelText('Minimum rated') returns the select rendered by CreatorsPage for the minimum-sample control, so the element is an HTMLSelectElement.
    const select = await screen.findByLabelText('Minimum rated') as HTMLSelectElement
    expect([...select.options].map((option) => option.textContent)).toEqual([
      'Any',
      '3+',
      '5+',
      '10+',
      '25+',
    ])
  })

  it('flags a high average backed by a tiny sample', async () => {
    serveList({
        items: [
          makeItem({ canonical_creator_key: 'creator:1', average_rating: 5.0, ratings_count: 2 }),
          makeItem({ canonical_creator_key: 'creator:2', average_rating: 5.0, ratings_count: 12 }),
        ],
        total: 2,
      })

    renderPage()

    expect(await screen.findByText('small sample')).toBeTruthy()
  })
})

describe('CreatorsPage small-sample explanation (#3627)', async () => {
  async function sampleRow(ratingsCount = 2, averageRating: number | null = 5.0) {
    serveList({
        items: [
          makeItem({
            canonical_creator_key: 'creator:1',
            average_rating: averageRating,
            ratings_count: ratingsCount,
          }),
        ],
        total: 1,
      })
    renderPage()
    await screen.findByText('A Creator')
  }

  function sampleBadge(): HTMLElement | null {
    return screen.queryByRole('button', { name: /Small sample/ })
  }

  it('keeps the explanation collapsed until the reader activates it', async () => {
    await sampleRow()

    const badge = screen.getByRole('button', { name: /Small sample/ })
    const panel = document.getElementById(badge.getAttribute('aria-controls') ?? '')
    expect(panel).not.toBeNull()
    expect(panel).not.toBeVisible()
    expect(badge.getAttribute('aria-expanded')).toBe('false')

    fireEvent.click(badge)

    expect(badge.getAttribute('aria-expanded')).toBe('true')
    expect(panel).toBeVisible()
    expect(panel).toHaveTextContent(/may be less representative/)
    expect(panel).toHaveTextContent(/confidence\/context indicator/)
  })

  it('keeps the small-sample control outside the creator row link', async () => {
    await sampleRow()

    const badge = screen.getByRole('button', { name: /Small sample/ })
    expect(badge.closest('a')).toBeNull()
  })

  it('exposes a theme focus ring and wraps the expanded explanation', async () => {
    await sampleRow()

    const badge = screen.getByRole('button', { name: /Small sample/ })
    expect(badge.className).toContain('focus-visible:ring-2')
    expect(badge.className).toContain('focus-visible:ring-[var(--theme-focus-ring)]')

    fireEvent.click(badge)

    const panel = document.getElementById(badge.getAttribute('aria-controls') ?? '')
    expect(panel).not.toBeNull()
    expect(panel?.className).toContain('basis-full')
    expect(panel?.className).toContain('break-words')
    expect(panel?.parentElement?.className).toContain('flex-wrap')
  })

  it('links the explanation to the canonical glossary anchor', async () => {
    await sampleRow()

    fireEvent.click(screen.getByRole('button', { name: /Small sample/ }))

    expect(screen.getByRole('link', { name: 'Glossary' })).toHaveAttribute(
      'href',
      '/glossary#small-sample',
    )
  })

  it('closes on Escape from inside the explanation and returns focus to the control', async () => {
    await sampleRow()

    const badge = screen.getByRole('button', { name: /Small sample/ })
    fireEvent.click(badge)

    const glossaryLink = screen.getByRole('link', { name: 'Glossary' })
    glossaryLink.focus()
    fireEvent.keyDown(glossaryLink, { key: 'Escape' })

    expect(badge.getAttribute('aria-expanded')).toBe('false')
    expect(document.getElementById(badge.getAttribute('aria-controls') ?? '')).not.toBeVisible()
    expect(document.activeElement).toBe(badge)
  })

  // Guards the authoritative production threshold (#3627 asked for "three";
  // the shipped creator metric has always used five, and the issue forbids
  // changing it). Counts are headline-rated distinct comics.
  it.each([1, 2, 4])('flags a creator with %i rated comics', async (count) => {
    await sampleRow(count)

    const badge = screen.getByRole('button', { name: /Small sample/ })
    const panel = document.getElementById(badge.getAttribute('aria-controls') ?? '')
    expect(panel).not.toBeVisible()

    fireEvent.click(badge)

    expect(panel).toBeVisible()
  })

  it.each([5, 6])('does not flag a creator with %i rated comics', async (count) => {
    await sampleRow(count)

    expect(sampleBadge()).toBeNull()
  })

  it('does not flag an unrated creator that has no average yet', async () => {
    await sampleRow(0, null)

    expect(sampleBadge()).toBeNull()
    expect(screen.getByText('unrated')).toBeInTheDocument()
  })
})

describe('CreatorsPage comparison selection URL contract', () => {
  it('restores checked creators from a keyed URL and keeps each one uncheckable', async () => {
    selectionState()

    renderPage(undefined, '/creators?keys=creator:7,creator:12')

    const brian = await screen.findByLabelText('Select Brian K. Vaughan for comparison')
    const steve = screen.getByLabelText('Select Steve McNiven for comparison')
    expect(brian).toBeChecked()
    expect(steve).toBeChecked()
    expect(brian).not.toBeDisabled()
    expect(steve).not.toBeDisabled()
    expect(screen.getByLabelText('Select Fiona Staples for comparison')).not.toBeChecked()
    expect(screen.getByText('2 of 4 selected for comparison')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Compare' })).toBeInTheDocument()
  })

  it('drops malformed keys and collapses duplicate keys instead of trusting the URL', async () => {
    selectionState()

    renderPage(
      undefined,
      '/creators?keys=creator:7,creator:7,bogus,creator:invalid,creator:12,9',
    )

    expect(await screen.findByText('2 of 4 selected for comparison')).toBeInTheDocument()
    expect(screen.getByLabelText('Select Brian K. Vaughan for comparison')).toBeChecked()
    expect(screen.getByLabelText('Select Steve McNiven for comparison')).toBeChecked()
    expect(screen.getByLabelText('Select Fiona Staples for comparison')).not.toBeChecked()
  })

  it('caps a restored selection at the four-creator maximum', async () => {
    serveList({
        items: [1, 2, 3, 4, 5].map((id) =>
          makeItem({ canonical_creator_key: `creator:${id}`, display_name: `Creator ${id}` }),
        ),
        total: 5,
      })

    renderPage(
      undefined,
      '/creators?keys=creator:1,creator:2,creator:3,creator:4,creator:5',
    )

    expect(await screen.findByText('4 of 4 selected for comparison')).toBeInTheDocument()
    for (const id of [1, 2, 3, 4]) {
      expect(screen.getByLabelText(`Select Creator ${id} for comparison`)).toBeChecked()
    }
    expect(screen.getByLabelText('Select Creator 5 for comparison')).not.toBeChecked()
  })

  it('writes additions and removals back to the URL deterministically', async () => {
    selectionState()

    renderPage(undefined, '/creators?keys=creator:7')
    expect(currentKeysParam()).toBe('creator:7')

    fireEvent.click(await screen.findByLabelText('Select Steve McNiven for comparison'))
    expect(currentKeysParam()).toBe('creator:7,creator:12')

    fireEvent.click(screen.getByLabelText('Select Brian K. Vaughan for comparison'))
    expect(currentKeysParam()).toBe('creator:12')
    expect(screen.getByText('1 of 4 selected for comparison')).toBeInTheDocument()
  })

  it('preserves unrelated URL parameters when writing the selection', async () => {
    selectionState()

    renderPage(undefined, '/creators?keys=creator:7&theme=ink-gold')

    fireEvent.click(await screen.findByLabelText('Select Steve McNiven for comparison'))

    const search = new URLSearchParams(screen.getByTestId('location-search').textContent ?? '')
    expect(search.get('keys')).toBe('creator:7,creator:12')
    expect(search.get('theme')).toBe('ink-gold')
  })

  it('clears the keys parameter when the reader clears the selection', async () => {
    selectionState()

    renderPage(undefined, '/creators?keys=creator:7,creator:12')

    fireEvent.click(await screen.findByRole('button', { name: 'Clear selection' }))

    expect(currentKeysParam()).toBeNull()
    expect(screen.queryByText(/selected for comparison/)).not.toBeInTheDocument()
    expect(screen.getByLabelText('Select Brian K. Vaughan for comparison')).not.toBeChecked()
  })

  it('keeps restored creators selected through a browser Back/forward round trip to compare', async () => {
    selectionState()

    renderPage(
      [{ path: '/creators/compare', element: <CompareProbe /> }],
      '/creators?keys=creator:7,creator:12',
    )

    fireEvent.click(await screen.findByRole('button', { name: 'Compare' }))
    expect(screen.getByText(/Compare page/)).toHaveTextContent('creator:7,creator:12')

    fireEvent.click(screen.getByRole('button', { name: 'history back' }))
    expect(screen.getByLabelText('Select Brian K. Vaughan for comparison')).toBeChecked()
    expect(screen.getByLabelText('Select Steve McNiven for comparison')).toBeChecked()
    expect(screen.getByText('2 of 4 selected for comparison')).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'history forward' }))
    expect(screen.getByText(/Compare page/)).toHaveTextContent('creator:7,creator:12')
  })

  it('replaces one selected creator with another and re-compares with the exact new set', async () => {
    selectionState()

    renderPage(
      [{ path: '/creators/compare', element: <CompareProbe /> }],
      '/creators?keys=creator:7,creator:12',
    )

    fireEvent.click(await screen.findByLabelText('Select Brian K. Vaughan for comparison'))
    expect(screen.getByText('1 of 4 selected for comparison')).toBeInTheDocument()
    expect(currentKeysParam()).toBe('creator:12')
    expect(screen.queryByRole('button', { name: 'Compare' })).not.toBeInTheDocument()

    fireEvent.click(screen.getByLabelText('Select Fiona Staples for comparison'))
    expect(screen.getByText('2 of 4 selected for comparison')).toBeInTheDocument()
    expect(currentKeysParam()).toBe('creator:12,creator:13')

    fireEvent.click(screen.getByRole('button', { name: 'Compare' }))
    expect(screen.getByText(/Compare page/)).toHaveTextContent('creator:12,creator:13')
  })

  it('returns from the comparison screen through Change selection with the same creators selected', async () => {
    selectionState()

    renderPage(
      [{ path: '/creators/compare', element: <CreatorComparisonPage /> }],
      '/creators?keys=creator:7,creator:12',
    )

    fireEvent.click(await screen.findByRole('button', { name: 'Compare' }))
    expect(await screen.findByRole('heading', { name: 'Creator Comparison' })).toBeInTheDocument()
    expect(await screen.findByText('Comparing 2 creators')).toBeInTheDocument()

    fireEvent.click(await screen.findByRole('link', { name: 'Change selection' }))

    expect((currentKeysParam() ?? '').split(',').sort()).toEqual(['creator:12', 'creator:7'])
    expect(screen.getByLabelText('Select Brian K. Vaughan for comparison')).toBeChecked()
    expect(screen.getByLabelText('Select Steve McNiven for comparison')).toBeChecked()
    expect(screen.getByRole('button', { name: 'Compare' })).toBeInTheDocument()
  })

  it('does not let an unknown key consume a selection slot or crowd out a valid one', async () => {
    selectionState()

    renderPage(undefined, '/creators?keys=creator:9999,creator:7,creator:12')

    expect(await screen.findByText('2 of 4 selected for comparison')).toBeInTheDocument()
    expect(screen.getByLabelText('Select Brian K. Vaughan for comparison')).toBeChecked()
    expect(screen.getByLabelText('Select Steve McNiven for comparison')).toBeChecked()
    expect(screen.getByLabelText('Select Fiona Staples for comparison')).not.toBeChecked()
    // The unknown key is preserved in the URL (this page can't confirm it isn't a
    // real creator elsewhere in the list) but never occupies a selection slot.
    expect(currentKeysParam()).toBe('creator:9999,creator:7,creator:12')
  })

  it('lets a reader select four visible creators even with an unknown key in the URL', async () => {
    serveList({
        items: [1, 2, 3, 4].map((id) =>
          makeItem({ canonical_creator_key: `creator:${id}`, display_name: `Creator ${id}` }),
        ),
        total: 4,
      })

    renderPage(undefined, '/creators?keys=creator:9999')

    for (const id of [1, 2, 3, 4]) {
      fireEvent.click(await screen.findByLabelText(`Select Creator ${id} for comparison`))
    }

    expect(screen.getByText('4 of 4 selected for comparison')).toBeInTheDocument()
    for (const id of [1, 2, 3, 4]) {
      expect(screen.getByLabelText(`Select Creator ${id} for comparison`)).toBeChecked()
    }
    // The unknown key stays in the URL but the visible selection reaches the cap.
    expect(currentKeysParam()).toContain('creator:9999')
  })

  it('preserves a valid selection for a creator not on the current page', async () => {
    serveList({ items: [BRIAN], total: 2 })

    renderPage(undefined, '/creators?keys=creator:7,creator:13')

    expect(await screen.findByLabelText('Select Brian K. Vaughan for comparison')).toBeChecked()
    expect(screen.getByText('1 of 4 selected for comparison')).toBeInTheDocument()
    // A valid key for a creator not yet loaded must not be deleted from the URL,
    // so the selection survives list changes and can be checked once loaded (#4208).
    expect(currentKeysParam()).toBe('creator:7,creator:13')
  })

  it('deduplicates duplicate keys in the URL without inflating the counter', async () => {
    selectionState()

    renderPage(undefined, '/creators?keys=creator:7,creator:7,creator:12,creator:12')

    expect(await screen.findByText('2 of 4 selected for comparison')).toBeInTheDocument()
    expect(screen.getByLabelText('Select Brian K. Vaughan for comparison')).toBeChecked()
    expect(screen.getByLabelText('Select Steve McNiven for comparison')).toBeChecked()
    expect(screen.getByLabelText('Select Fiona Staples for comparison')).not.toBeChecked()
  })

  it('canonicalizes a duplicated selection URL instead of leaving repeated keys in place', async () => {
    selectionState()

    renderPage(undefined, '/creators?keys=creator:7,creator:7,creator:12,creator:12')

    // The repeat collapses in the durable URL too, so Change selection,
    // Compare, and a reload all carry the same two identities (#4208).
    await waitFor(() => expect((currentKeysParam() ?? '').split(',').sort()).toEqual(['creator:12', 'creator:7']))
  })

  it('carries deduplicated valid keys back through Change selection without inflating the counter', async () => {
    selectionState()

    renderPage(
      [{ path: '/creators/compare', element: <CreatorComparisonPage /> }],
      '/creators?keys=creator:7,creator:7,creator:12,creator:99999999',
    )

    // The duplicate collapses and the bogus key stays in the URL (this page
    // cannot confirm it is not a real creator elsewhere in the list), but the
    // visible counter never counts it (#4208).
    await waitFor(() => expect(currentKeysParam()).toBe('creator:7,creator:12,creator:99999999'))
    expect(await screen.findByText('2 of 4 selected for comparison')).toBeInTheDocument()
    expect(screen.getByLabelText('Select Brian K. Vaughan for comparison')).toBeChecked()
    expect(screen.getByLabelText('Select Steve McNiven for comparison')).toBeChecked()
    expect(screen.getByLabelText('Select Fiona Staples for comparison')).not.toBeChecked()
    expect(screen.getByRole('button', { name: 'Compare' })).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Compare' }))

    await waitFor(() =>
      expect(screen.getByRole('heading', { name: 'Creator Comparison' })).toBeInTheDocument(),
    )
    // Change selection returns the deduped set; the bogus key is dropped once
    // the comparison has resolved which keys are actually available (#4208).
    fireEvent.click(await screen.findByRole('link', { name: 'Change selection' }))

    await waitFor(() => expect((currentKeysParam() ?? '').split(',').sort()).toEqual(['creator:12', 'creator:7']))
    expect(screen.getByText('2 of 4 selected for comparison')).toBeInTheDocument()
    expect(screen.getByLabelText('Select Brian K. Vaughan for comparison')).toBeChecked()
    expect(screen.getByLabelText('Select Steve McNiven for comparison')).toBeChecked()
  })

  it('keeps an off-page selection when a visible checkbox is toggled', async () => {
    serveList({ items: [BRIAN, STEVE], total: 3 })

    renderPage(undefined, '/creators?keys=creator:7,creator:13')

    expect(await screen.findByText('1 of 4 selected for comparison')).toBeInTheDocument()

    fireEvent.click(screen.getByLabelText('Select Brian K. Vaughan for comparison'))

    // creator:13 is on a page that is not loaded yet; toggling a visible row
    // must not delete it, otherwise the selection is unrecoverable (#4208).
    expect(currentKeysParam()).toBe('creator:13')
    expect(screen.queryByText(/selected for comparison/)).not.toBeInTheDocument()
  })

  it('drops malformed keys from the URL while preserving valid selections', async () => {
    selectionState()

    renderPage(undefined, '/creators?keys=creator:7,bogus,creator:12,creator:invalid')

    expect(await screen.findByText('2 of 4 selected for comparison')).toBeInTheDocument()
    await waitFor(() => expect((currentKeysParam() ?? '').split(',').sort()).toEqual(['creator:12', 'creator:7']))
  })
})
