import { fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { PropsWithChildren } from 'react'
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import CreatorComparisonPage from '../pages/CreatorComparisonPage'
import type { useCreatorComparison } from '../hooks/useCreatorComparison'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'
import type {
  CreatorComparisonItem,
  CreatorComparisonResponse,
  CreatorMetricDrilldown,
} from '../types/index'
type HookResult = ReturnType<typeof useCreatorComparison>
const COMPLETE_COVERAGE = {
  rated_issues_total: 9,
  rated_issues_with_creator_metadata: 9,
  ratings_complete: true,
  read_unrated_issues_total: 1,
  read_unrated_issues_with_creator_metadata: 1,
  read_unrated_complete: true,
  unread_issues_total: 2,
  unread_issues_with_creator_metadata: 2,
  upcoming_complete: true,
}
function makeItem(overrides: Partial<CreatorComparisonItem> & { canonical_creator_key: string }): CreatorComparisonItem {
  return {
    display_name: 'A Creator',
    normalized_roles: ['writer'],
    average_rating: 4.5,
    median_rating: 4.5,
    ratings_count: 4,
    rating_distribution: { '5': 2, '4': 2 },
    top_rating_rate: 0.5,
    role_stats: [{ role: 'writer', issue_count: 4, rated_issue_count: 4, average_rating: 4.5 }],
    strongest_series: [
      { thread_id: 1, thread_title: 'Saga', issue_count: 4, rated_issue_count: 3, average_rating: 4.7 },
    ],
    min_rated_issues_per_series: 5,
    unread_upcoming_count: 2,
    read_unrated_count: 1,
    unread_issue_refs: [],
    read_unrated_issue_refs: [],
    max_issue_refs_per_group: 5,
    insufficient_data: false,
    ...overrides,
  }
}
function makeResponse(overrides: Partial<CreatorComparisonResponse> = {}): CreatorComparisonResponse {
  return {
    comparisons: {},
    coverage: COMPLETE_COVERAGE,
    insufficient_data_keys: [],
    ...overrides,
  }
}
let transport: ReadingListTransport
let servedComparison: CreatorComparisonResponse | undefined
let comparisonQueue: Array<LedgerResponse | Promise<LedgerResponse>>
function serveHook(state: HookResult) {
  servedComparison = state.data
  if (state.isPending) comparisonQueue.push(new Promise(() => undefined))
  else if (state.isError) {
    // SAFETY: test error fixtures carry an optional axios-style response status
    const status = (state.error as { response?: { status?: number } } | undefined)?.response?.status ?? 500
    comparisonQueue.push({ status, data: { detail: 'down' } })
  }
}
function comparisonCalls() { return transport.calls('GET /api/v2/creators/compare') }
function drilldownCalls() { return transport.ledger.requests().filter((r) => r.path.includes('/metrics/')) }
function baseHook(overrides: Partial<HookResult> = {}): HookResult {
  return {
    data: undefined,
    isPending: false,
    isError: false,
    error: null,
    ...overrides,
  }
}
async function settleComparison() { await waitFor(() => expect(screen.queryByLabelText('Loading creator comparison')).not.toBeInTheDocument(), { timeout: 3000 }).catch(() => undefined) }
function wrapper({ children }: PropsWithChildren) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return <QueryClientProvider client={client}>{children}</QueryClientProvider> }
async function renderAt(keysQuery: string | null) {
  const entry = keysQuery == null ? '/creators/compare' : `/creators/compare?keys=${keysQuery}`
  const result = render(<MemoryRouter initialEntries={[entry]}><Routes><Route path="/creators/compare" element={<CreatorComparisonPage />} /></Routes></MemoryRouter>, { wrapper })
  await settleComparison()
  return result
}
/** Surfaces the live URL so tests can assert the durable `keys` contract. */
function LocationProbe() {
  const location = useLocation()
  return <div data-testid="location-search">{location.search}</div>
}
/** Renders compare together with the real `/creators` list destination. */
async function renderWithCreatorsList(keysQuery: string) {
  const result = render(<MemoryRouter initialEntries={[`/creators/compare?keys=${keysQuery}`]}><LocationProbe /><Routes><Route path="/creators" element={<div>Creators list</div>} /><Route path="/creators/compare" element={<CreatorComparisonPage />} /></Routes></MemoryRouter>, { wrapper })
  await settleComparison()
  return result
}
function currentKeysParam(): string | null {
  const search = screen.getByTestId('location-search').textContent ?? ''
  return new URLSearchParams(search).get('keys')
}
beforeEach(() => {
  servedComparison = undefined
  comparisonQueue = []
  const handlers: HandlerMap = {
    'GET /api/v2/creators/compare': () => (comparisonQueue.length > 0 ? comparisonQueue.shift()! : { data: servedComparison }),
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
  }
  for (const key of ['creator:7', 'creator:12'])
    for (const metric of ['average-rating', 'median-rating', 'rating-distribution', 'role-stats', 'series-stats'])
      handlers[`GET /api/v2/creators/${key}/metrics/${metric}`] = () => ({ data: makeDrilldown(metric, key) })
  transport = installReadingListTransport(handlers)
})
afterEach(() => {
  const unhandled = transport.ledger.unhandled(); transport.restore(); expect(unhandled).toEqual([])
})
describe('CreatorComparisonPage', () => {
  it('prompts for a 2-4 creator selection instead of fetching', async () => {
    for (const keys of [null, 'creator:7', 'creator:1,creator:2,creator:3,creator:4,creator:5']) {
      const { unmount } = await renderAt(keys)
      expect(screen.getByRole('heading', { name: 'Creator Comparison' })).toBeInTheDocument()
      expect(screen.getByText(/Select 2 to 4 creators from the/)).toBeInTheDocument()
      unmount()
    }
    expect(comparisonCalls()).toEqual([])
  })

  it('renders loading skeletons while the comparison is pending', async () => {
    serveHook(baseHook({ isPending: true }))

    await renderAt('creator:7,creator:12')

    expect(screen.getByLabelText('Loading creator comparison')).toBeInTheDocument()
  })

  it('renders a recoverable error that preserves library state', async () => {
    serveHook(baseHook({ isError: true, error: new Error('boom') }))

    await renderAt('creator:7,creator:12')

    expect(screen.getByRole('heading', { name: 'Could not load comparison' })).toBeInTheDocument()
    expect(screen.getByText('The comparison failed to load. Your data is unchanged.')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Try again' })).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'Back to Creators' })).toBeInTheDocument()
  })

  it('explains unknown creators without offering a retry', async () => {
    const notFound = Object.assign(new Error('missing'), { response: { status: 404 } })
    serveHook(baseHook({ isError: true, error: notFound }))

    await renderAt('creator:7,creator:999')

    expect(screen.getByRole('heading', { name: 'Creators not found' })).toBeInTheDocument()
    expect(screen.getByText('One or more creators are not in your library.')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Try again' })).not.toBeInTheDocument()
  })

  it('renders side-by-side personal metrics with sample sizes and navigable series', async () => {
    serveHook(
      baseHook({
        data: makeResponse({
          comparisons: {
            'creator:7': makeItem({
              canonical_creator_key: 'creator:7',
              display_name: 'Brian K. Vaughan',
              normalized_roles: ['writer', 'editor'],
              rating_distribution: { '5': 2, '4.5': 1, '4': 1 },
            }),
            'creator:12': makeItem({
              canonical_creator_key: 'creator:12',
              display_name: 'Steve McNiven',
              average_rating: 3.8,
              median_rating: 4,
              ratings_count: 5,
              top_rating_rate: 0.2,
              strongest_series: [
                {
                  thread_id: 2,
                  thread_title: 'Old Man Logan',
                  issue_count: 3,
                  rated_issue_count: 3,
                  average_rating: 3.5,
                },
              ],
              read_unrated_count: 0,
            }),
          },
        }),
      }),
    )

    await renderAt('creator:7,creator:12')

    expect(screen.getByText('Comparing 2 creators')).toBeInTheDocument()
    expect(screen.getByLabelText('Average rating 4.5 out of 5 from 4 ratings')).toBeInTheDocument()
    expect(screen.getByLabelText('Average rating 3.8 out of 5 from 5 ratings')).toBeInTheDocument()
    expect(screen.getByText('writer, editor')).toBeInTheDocument()
    expect(screen.getByText('50.0%')).toBeInTheDocument()
    expect(screen.getByText('20.0%')).toBeInTheDocument()
    expect(screen.getByText('Read with no stored rating')).toBeInTheDocument()

    const creatorLink = screen.getByRole('link', { name: 'Brian K. Vaughan' })
    expect(creatorLink).toHaveAttribute('href', '/creators/creator%3A7')
    const seriesLink = screen.getByRole('link', { name: /Saga/ })
    expect(seriesLink).toHaveAttribute('href', '/thread/1')

    const distributions = screen.getAllByTestId('rating-distribution')
    expect(distributions).toHaveLength(2)
    const vaughanBars = within(distributions[0]).getAllByRole('listitem')
    // Only buckets with at least one rating render (#3329): { '5': 2, '4.5': 1, '4': 1 }.
    expect(vaughanBars).toHaveLength(3)
    expect(vaughanBars).toContainEqual(expect.objectContaining({ ariaLabel: '4★: 1 rating, 25.0%' }))
  })

  it('marks thin samples and partial metadata explicitly instead of implying totals', async () => {
    serveHook(
      baseHook({
        data: makeResponse({
          comparisons: {
            'creator:12': makeItem({
              canonical_creator_key: 'creator:12',
              display_name: 'Steve McNiven',
              ratings_count: 2,
              insufficient_data: true,
            }),
          },
          coverage: { ...COMPLETE_COVERAGE, ratings_complete: false },
          insufficient_data_keys: ['creator:12'],
        }),
      }),
    )

    await renderAt('creator:7,creator:12')

    expect(screen.getByText('Comparing 1 creator')).toBeInTheDocument()
    expect(screen.getByText('Small sample')).toBeInTheDocument()
    expect(screen.getByText(/fewer than 5 rated comics/)).toBeInTheDocument()
    expect(screen.getByText(/less representative/)).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'Glossary' })).toHaveAttribute(
      'href',
      '/glossary#small-sample',
    )
    expect(screen.queryByText(/Affected:/)).not.toBeInTheDocument()
    expect(screen.getByRole('note')).toHaveTextContent('The real counts may be higher.')
  })

  it('labels unread work truthfully and drills into the supporting issues', async () => {
    serveHook(
      baseHook({
        data: makeResponse({
          comparisons: {
            'creator:7': makeItem({
              canonical_creator_key: 'creator:7',
              display_name: 'Brian K. Vaughan',
              unread_upcoming_count: 2,
              unread_issue_refs: [
                { issue_id: 11, thread_id: 1, thread_title: 'Saga', issue_number: '1', status: 'unread' },
                { issue_id: 12, thread_id: 1, thread_title: 'Saga', issue_number: '2', status: 'unread' },
              ],
              read_unrated_count: 1,
              read_unrated_issue_refs: [
                { issue_id: 21, thread_id: 2, thread_title: 'Y: The Last Man', issue_number: '5', status: 'read' },
              ],
            }),
          },
        }),
      }),
    )

    await renderAt('creator:7,creator:12')

    // No label may imply queue/upcoming semantics for a plain unread count.
    expect(screen.queryByText(/Upcoming in ComicPile/)).not.toBeInTheDocument()
    expect(screen.queryByText(/upcoming/i, { selector: 'p' })).not.toBeInTheDocument()
    expect(screen.getByText('Unread in your library')).toBeInTheDocument()
    expect(
      screen.getByText(/not their order in My Comics or roll eligibility/),
    ).toBeInTheDocument()

    // The read-without-rating label states the stored-rating fact explicitly.
    expect(screen.getByText('Read with no stored rating')).toBeInTheDocument()
    expect(
      screen.getByText('Read issues by this creator with no stored rating.'),
    ).toBeInTheDocument()

    // Both counts drill into the supporting creator-attributed issues, and each
    // drilldown row deep-links to that exact canonical issue (#3626).
    const sagaLinks = screen.getAllByRole('link', { name: /Saga #/ })
    expect(sagaLinks).toHaveLength(2)
    expect(sagaLinks[0]).toHaveAttribute('href', '/thread/1?issue=11#issue-11')
    expect(sagaLinks[1]).toHaveAttribute('href', '/thread/1?issue=12#issue-12')
    expect(screen.getByRole('link', { name: 'Y: The Last Man #5' })).toHaveAttribute(
      'href',
      '/thread/2?issue=21#issue-21',
    )
  })

  it('quantifies partial rated and unread coverage as lower bounds', async () => {
    serveHook(
      baseHook({
        data: makeResponse({
          comparisons: {
            'creator:7': makeItem({ canonical_creator_key: 'creator:7' }),
          },
          coverage: {
            ...COMPLETE_COVERAGE,
            rated_issues_total: 9,
            rated_issues_with_creator_metadata: 7,
            ratings_complete: false,
            unread_issues_total: 5,
            unread_issues_with_creator_metadata: 4,
            upcoming_complete: false,
          },
        }),
      }),
    )

    await renderAt('creator:7,creator:12')

    const note = screen.getByRole('note')
    expect(note).toHaveTextContent('7 of 9 rated issues')
    expect(note).toHaveTextContent('4 of 5 unread issues')
    expect(note).toHaveTextContent('The real counts may be higher.')
    expect(note).toHaveTextContent(/cannot be counted toward any creator/)
  })

  it('quantifies partial read-without-rating coverage as a lower bound', async () => {
    serveHook(
      baseHook({
        data: makeResponse({
          comparisons: {
            'creator:7': makeItem({ canonical_creator_key: 'creator:7' }),
          },
          coverage: {
            ...COMPLETE_COVERAGE,
            read_unrated_issues_total: 3,
            read_unrated_issues_with_creator_metadata: 2,
            read_unrated_complete: false,
          },
        }),
      }),
    )

    await renderAt('creator:7,creator:12')

    const note = screen.getByRole('note')
    expect(note).toHaveTextContent('2 of 3 read issues with no stored rating')
    expect(note).toHaveTextContent('The real counts may be higher.')
  })

  it('truncates a large read-without-rating drilldown with a bounded sample', async () => {
    const refs = [1, 2, 3, 4, 5].map((n) => ({
      issue_id: 100 + n,
      thread_id: 9,
      thread_title: 'Prolific Run',
      issue_number: String(n),
      status: 'read',
    }))
    serveHook(
      baseHook({
        data: makeResponse({
          comparisons: {
            'creator:7': makeItem({
              canonical_creator_key: 'creator:7',
              display_name: 'Prolific Writer',
              read_unrated_count: 8,
              read_unrated_issue_refs: refs,
            }),
          },
        }),
      }),
    )

    await renderAt('creator:7,creator:12')

    expect(screen.getByText('Read with no stored rating')).toBeInTheDocument()
    expect(screen.getAllByRole('link', { name: /Prolific Run #/ })).toHaveLength(5)
    expect(screen.getByText(/Showing 5 of 8/)).toBeInTheDocument()
    expect(
      screen.getByRole('link', { name: 'See the full list on creator detail.' }),
    ).toHaveAttribute('href', '/creators/creator%3A7')
  })

  it('does not attach a small-sample warning to creators that are not in the comparison', async () => {
    serveHook(
      baseHook({
        data: makeResponse({
          comparisons: {},
          insufficient_data_keys: ['creator:404'],
        }),
      }),
    )

    await renderAt('creator:404,creator:405')

    expect(
      screen.getByText(/None of the selected creators are available in your library/),
    ).toBeInTheDocument()
    expect(screen.queryByText(/Small sample/)).not.toBeInTheDocument()
  })

  it('renders unrated creators without manufacturing equivalence', async () => {
    serveHook(
      baseHook({
        data: makeResponse({
          comparisons: {
            'creator:333': makeItem({
              canonical_creator_key: 'creator:333',
              display_name: 'Mystery Writer',
              normalized_roles: [],
              average_rating: null,
              median_rating: null,
              ratings_count: 0,
              rating_distribution: {},
              top_rating_rate: null,
              role_stats: [{ role: 'artist', issue_count: 2, rated_issue_count: 0, average_rating: null }],
              strongest_series: [],
              min_rated_issues_per_series: 5,
              unread_upcoming_count: 0,
              read_unrated_count: 0,
            }),
          },
        }),
      }),
    )

    await renderAt('creator:7,creator:333')

    // A creator resolved under a canonical key links to its detail page; the
    // card never manufactures a heading-level identity in its place.
    const mysteryLink = screen.getByRole('link', { name: 'Mystery Writer' })
    expect(mysteryLink).toHaveAttribute('href', '/creators/creator%3A333')
    // "No ratings yet" appears in average, median, and distribution (3 places)
    expect(screen.getAllByText('No ratings yet')).toHaveLength(3)
    expect(screen.getByText('N/A')).toBeInTheDocument()
    expect(screen.getByText(/unrated/)).toBeInTheDocument()
    expect(screen.queryByText('Read with no stored rating')).not.toBeInTheDocument()
    // Below the minimum rated sample the section explains itself instead of
    // silently omitting ranked series.
    expect(screen.getByText(/No series has 5 rated issues yet/)).toBeInTheDocument()
  })

  it('shows the rated sample beside each strongest series and ranks by rating strength', async () => {
    serveHook(
      baseHook({
        data: makeResponse({
          comparisons: {
            'creator:7': makeItem({
              canonical_creator_key: 'creator:7',
              strongest_series: [
                {
                  thread_id: 5,
                  thread_title: 'Saga',
                  issue_count: 4,
                  rated_issue_count: 3,
                  average_rating: 4.7,
                },
              ],
            }),
          },
        }),
      }),
    )

    await renderAt('creator:7,creator:12')

    expect(screen.getByText('4 issues')).toBeInTheDocument()
    expect(screen.getByText('3 rated')).toBeInTheDocument()
    expect(screen.getByLabelText('Average 4.7 out of 5')).toBeInTheDocument()
  })

  it('pairs each role average with its rated denominator instead of the credited total', async () => {
    serveHook(
      baseHook({
        data: makeResponse({
          comparisons: {
            'creator:7': makeItem({
              canonical_creator_key: 'creator:7',
              role_stats: [
                { role: 'writer', issue_count: 4, rated_issue_count: 2, average_rating: 4.5 },
                { role: 'colorist', issue_count: 3, rated_issue_count: 3, average_rating: 3.0 },
                { role: 'letterer', issue_count: 1, rated_issue_count: 0, average_rating: null },
              ],
            }),
          },
        }),
      }),
    )

    await renderAt('creator:7,creator:12')

    // A partially rated role shows credited and rated counts side by side, so
    // 4.5 cannot be read as an average over all 4 credited issues.
    const writerRow = screen.getByTitle('writer').closest('li')!
    expect(writerRow).toHaveTextContent('4 issues · 2 rated ·')
    expect(within(writerRow).getByLabelText('Average 4.5 out of 5 as writer')).toBeInTheDocument()

    // A fully rated role still labels both counts.
    const coloristRow = screen.getByTitle('colorist').closest('li')!
    expect(coloristRow).toHaveTextContent('3 issues · 3 rated ·')

    // A zero-rated role stays truthful: no fake 0.0★ is manufactured.
    const lettererRow = screen.getByTitle('letterer').closest('li')!
    expect(lettererRow).toHaveTextContent('1 issue · 0 rated · unrated')
    expect(lettererRow.textContent).not.toContain('★')

    // Overlapping roles are disclosed rather than implied.
    expect(
      screen.getByText(/Issues may appear under multiple roles/),
    ).toBeInTheDocument()
  })

  it('explains an empty comparison instead of rendering empty cards', async () => {
    serveHook(baseHook({ data: makeResponse() }))

    await renderAt('creator:7,creator:12')

    expect(screen.getByText('Comparing 0 creators')).toBeInTheDocument()
    expect(
      screen.getByText('None of the selected creators are available in your library — the comparison can only include creators with issues credited to them in your library.'),
    ).toBeInTheDocument()
  })

  it('accepts comma-separated keys with surrounding whitespace because the hook trims them (#3462)', async () => {
    serveHook(
      baseHook({
        data: makeResponse({
          comparisons: {
            'creator:7': makeItem({ canonical_creator_key: 'creator:7', display_name: 'Brian K. Vaughan' }),
            'creator:12': makeItem({ canonical_creator_key: 'creator:12', display_name: 'Steve McNiven' }),
          },
        }),
      }),
    )

    // %20 decodes to a space after the comma; normalizeKeys trims it, so the
    // page must not reject the same link as malformed.
    await renderAt('creator:7,%20creator:12')

    expect(screen.getByText('Comparing 2 creators')).toBeInTheDocument()
    expect(screen.queryByText(/Invalid creator key format/)).not.toBeInTheDocument()
    expect(comparisonCalls()[0]?.query.keys).toEqual(['creator:12,creator:7'])
  })

  it('shows the mixed-result notice with a warning-tinted background the browser accepts (#3462)', async () => {
    serveHook(
      baseHook({
        data: makeResponse({
          comparisons: {
            'creator:7': makeItem({ canonical_creator_key: 'creator:7', display_name: 'Brian K. Vaughan' }),
          },
        }),
      }),
    )

    await renderAt('creator:7,creator:99999')

    const alert = screen.getByRole('alert')
    expect(alert).toHaveTextContent('One or more requested creators could not be included')
    // `var(--theme-warning)/10` is invalid CSS that browsers silently drop;
    // the notice must carry a real color-mix expression instead.
    expect(alert.style.backgroundColor).toBe(
      'color-mix(in srgb, var(--theme-warning) 10%, transparent)',
    )
  })

  it('keeps role chips on one clipped line instead of breaking words mid-word (#3237)', async () => {
    const longRole = 'interior pencils and inks'
    serveHook(
      baseHook({
        data: makeResponse({
          comparisons: {
            'creator:7': makeItem({
              canonical_creator_key: 'creator:7',
              role_stats: [
                { role: 'colorist', issue_count: 4, rated_issue_count: 4, average_rating: 4.5 },
                { role: longRole, issue_count: 2, rated_issue_count: 0, average_rating: null },
              ],
            }),
          },
        }),
      }),
    )

    await renderAt('creator:7,creator:12')

    const shortChip = screen.getByText('colorist')
    expect(shortChip).toHaveClass('truncate')
    expect(shortChip).not.toHaveClass('break-words')

    const longChip = screen.getByText(longRole)
    expect(longChip).toHaveClass('truncate')
    expect(longChip).toHaveAttribute('title', longRole)
  })

  it('normalizes distribution bars to a shared 0-100% scale (count / ratings_count)', async () => {
    serveHook(
      baseHook({
        data: makeResponse({
          comparisons: {
            'creator:100': makeItem({
              canonical_creator_key: 'creator:100',
              display_name: 'Few Ratings Creator',
              ratings_count: 4,
              rating_distribution: { '5': 4 },
            }),
            'creator:101': makeItem({
              canonical_creator_key: 'creator:101',
              display_name: 'Many Ratings Creator',
              average_rating: 4.2,
              median_rating: 4.5,
              ratings_count: 100,
              rating_distribution: { '5': 4, '4': 1, '3': 1, '2': 1, '1': 1 },
            }),
          },
        }),
      }),
    )

    await renderAt('creator:100,creator:101')

    // Each bar is bucket_count / creator_ratings_count, so bars are directly
    // comparable regardless of sample size.
    const distributions = screen.getAllByTestId('rating-distribution')
    const smallDistribution = distributions[0]
    expect(smallDistribution).toHaveTextContent('4 · 100.0%')
    // Screen-reader label for the full 5★ bucket row. Only the rated step
    // renders (#3329).
    const smallRows = within(smallDistribution).getAllByRole('listitem')
    expect(smallRows).toHaveLength(1)
    expect(smallRows[0]).toHaveAttribute('aria-label', '5★: 4 ratings, 100.0%')
  })

  it('prevents unequal sample sizes from rendering visually equivalent bars', async () => {
    serveHook(
      baseHook({
        data: makeResponse({
          comparisons: {
            'creator:100': makeItem({
              canonical_creator_key: 'creator:100',
              display_name: 'Few Ratings Creator',
              ratings_count: 4,
              rating_distribution: { '5': 4 },
            }),
            'creator:101': makeItem({
              canonical_creator_key: 'creator:101',
              display_name: 'Many Ratings Creator',
              average_rating: 4.2,
              median_rating: 4.5,
              ratings_count: 100,
              rating_distribution: { '5': 4, '4': 1, '3': 1, '2': 1, '1': 1 },
            }),
          },
        }),
      }),
    )

    await renderAt('creator:100,creator:101')

    const distributions = screen.getAllByTestId('rating-distribution')
    const largeDistribution = distributions[1]
    expect(largeDistribution).toHaveTextContent('4 · 4.0%')
    expect(largeDistribution).toHaveTextContent('1 · 1.0%')
  })

  it('renders ties correctly: identical counts with different totals yield different percentages', async () => {
    serveHook(
      baseHook({
        data: makeResponse({
          comparisons: {
            'creator:200': makeItem({
              canonical_creator_key: 'creator:200',
              display_name: 'Creator A',
              ratings_count: 4,
              rating_distribution: { '4': 2, '5': 2 },
            }),
            'creator:201': makeItem({
              canonical_creator_key: 'creator:201',
              display_name: 'Creator B',
              average_rating: 4.5,
              median_rating: 4.5,
              ratings_count: 100,
              rating_distribution: { '4': 2, '5': 2 },
            }),
          },
        }),
      }),
    )

    await renderAt('creator:200,creator:201')

    const distributions = screen.getAllByTestId('rating-distribution')
    const aDistribution = distributions[0]
    const bDistribution = distributions[1]
    // Same raw counts, same totals -> identical labels.
    expect(aDistribution).toHaveTextContent('2 · 50.0%')
    expect(bDistribution).toHaveTextContent('2 · 2.0%')
  })

  it('handles zero ratings without percentage artifacts', async () => {
    serveHook(
      baseHook({
        data: makeResponse({
          comparisons: {
            'creator:202': makeItem({
              canonical_creator_key: 'creator:202',
              display_name: 'Unrated Creator',
              average_rating: null,
              median_rating: null,
              ratings_count: 0,
              rating_distribution: {},
              top_rating_rate: null,
              role_stats: [{ role: 'writer', issue_count: 0, rated_issue_count: 0, average_rating: null }],
              strongest_series: [],
              unread_upcoming_count: 0,
              read_unrated_count: 0,
              insufficient_data: false,
            }),
            'creator:203': makeItem({
              canonical_creator_key: 'creator:203',
              display_name: 'Other Creator',
              average_rating: 4,
              median_rating: 4,
              ratings_count: 10,
              rating_distribution: { '4': 10 },
            }),
          },
        }),
      }),
    )

    await renderAt('creator:202,creator:203')

    const distributions = screen.getAllByTestId('rating-distribution')
    const noneDistribution = distributions[0]
    // Zero-count steps collapse (#3329): with no ratings the section says so
    // instead of rendering empty bar rows.
    expect(noneDistribution).toHaveTextContent('No ratings yet')
    expect(within(noneDistribution).queryByRole('listitem')).not.toBeInTheDocument()
  })

  it('keeps half-star buckets intact and computes their percentages from the headline sample', async () => {
    serveHook(
      baseHook({
        data: makeResponse({
          comparisons: {
            'creator:204': makeItem({
              canonical_creator_key: 'creator:204',
              display_name: 'Half-Star Creator',
              ratings_count: 4,
              rating_distribution: { '5': 1, '4.5': 1, '3.5': 1, '3': 1 },
            }),
          },
        }),
      }),
    )

    await renderAt('creator:204,creator:203')

    const distributions = screen.getAllByTestId('rating-distribution')
    const distribution = distributions[0]
    expect(distribution).toHaveTextContent('5★')
    expect(distribution).toHaveTextContent('4.5★')
    expect(distribution).toHaveTextContent('3.5★')
    expect(distribution).toHaveTextContent('3★')
    // Each is 1 of 4 = 25.0% of the headline rated sample. Only non-empty
    // buckets render, sorted descending (#3329).
    const rows = within(distribution).getAllByRole('listitem')
    expect(rows).toHaveLength(4)
    expect(rows[0]).toHaveAttribute('aria-label', '5★: 1 rating, 25.0%')
    expect(rows[1]).toHaveAttribute('aria-label', '4.5★: 1 rating, 25.0%')
    expect(rows[2]).toHaveAttribute('aria-label', '3.5★: 1 rating, 25.0%')
    expect(rows[3]).toHaveAttribute('aria-label', '3★: 1 rating, 25.0%')
  })

  it('labels distribution rows with bucket, count, percentage and the region the sample size', async () => {
    serveHook(
      baseHook({
        data: makeResponse({
          comparisons: {
            'creator:801': makeItem({
              canonical_creator_key: 'creator:801',
              display_name: 'Sample Creator',
              ratings_count: 8,
              rating_distribution: { '4': 4, '5': 4 },
            }),
            'creator:802': makeItem({
              canonical_creator_key: 'creator:802',
              display_name: 'Other Creator',
            }),
          },
        }),
      }),
    )

    await renderAt('creator:801,creator:802')

    const distributions = screen.getAllByTestId('rating-distribution')
    expect(distributions).toHaveLength(2)
    expect(distributions[0]).toHaveAttribute(
      'aria-label',
      'Rating distribution across 8 rated issues',
    )
    const rows = within(distributions[0]).getAllByRole('listitem')
    // Only non-empty buckets render, sorted descending (#3329).
    expect(rows).toHaveLength(2)
    expect(rows[0]).toHaveAttribute('aria-label', '5★: 4 ratings, 50.0%')
    expect(rows[1]).toHaveAttribute('aria-label', '4★: 4 ratings, 50.0%')
  })

  it('renders only rated steps on a low-data card instead of empty rows (#3329)', async () => {
    serveHook(
      baseHook({
        data: makeResponse({
          comparisons: {
            'creator:803': makeItem({
              canonical_creator_key: 'creator:803',
              display_name: 'Thin Sample Creator',
              average_rating: 3,
              median_rating: 3,
              ratings_count: 1,
              rating_distribution: { '3': 1 },
              top_rating_rate: 0,
              insufficient_data: true,
            }),
            'creator:804': makeItem({
              canonical_creator_key: 'creator:804',
              display_name: 'Other Creator',
            }),
          },
        }),
      }),
    )

    await renderAt('creator:803,creator:804')

    const distributions = screen.getAllByTestId('rating-distribution')
    const thinDistribution = distributions[0]
    // One rated issue at 3 stars: exactly one row, no empty 5/4.5/4/... rows.
    const rows = within(thinDistribution).getAllByRole('listitem')
    expect(rows).toHaveLength(1)
    expect(rows[0]).toHaveAttribute('aria-label', '3★: 1 rating, 100.0%')
    expect(thinDistribution).toHaveTextContent('1 · 100.0%')
    expect(thinDistribution).not.toHaveTextContent('5★')
  })

  it('renders the 0.5 bucket when it holds ratings instead of dropping it (#3329)', async () => {
    serveHook(
      baseHook({
        data: makeResponse({
          comparisons: {
            'creator:805': makeItem({
              canonical_creator_key: 'creator:805',
              display_name: 'Low Ratings Creator',
              average_rating: 2.75,
              median_rating: 2.75,
              ratings_count: 2,
              rating_distribution: { '5': 1, '0.5': 1 },
              top_rating_rate: 0.5,
            }),
            'creator:806': makeItem({
              canonical_creator_key: 'creator:806',
              display_name: 'Other Creator',
            }),
          },
        }),
      }),
    )

    await renderAt('creator:805,creator:806')

    const distributions = screen.getAllByTestId('rating-distribution')
    const rows = within(distributions[0]).getAllByRole('listitem')
    expect(rows).toHaveLength(2)
    expect(rows[0]).toHaveAttribute('aria-label', '5★: 1 rating, 50.0%')
    expect(rows[1]).toHaveAttribute('aria-label', '0.5★: 1 rating, 50.0%')
  })

  it('renders four creators and keeps each detail cell span-full so it cannot force an overflow column (#3459)', async () => {
    serveHook(
      baseHook({
        data: makeResponse({
          comparisons: {
            'creator:1': makeItem({ canonical_creator_key: 'creator:1', display_name: 'Creator One' }),
            'creator:2': makeItem({ canonical_creator_key: 'creator:2', display_name: 'Creator Two' }),
            'creator:3': makeItem({ canonical_creator_key: 'creator:3', display_name: 'Creator Three' }),
            'creator:4': makeItem({ canonical_creator_key: 'creator:4', display_name: 'Creator Four' }),
          },
        }),
      }),
    )

    await renderAt('creator:1,creator:2,creator:3,creator:4')

    expect(screen.getByText('Comparing 4 creators')).toBeInTheDocument()
    const cards = screen.getAllByTestId('creator-comparison-card')
    expect(cards).toHaveLength(4)

    // Full-width detail cells span the whole row instead of forcing an implicit
    // second grid column that ran past the card edge (the #3459 overflow).
    // Rendered packing itself is asserted in the Chromium spec.
    const distributionCell = within(cards[0])
      .getByTestId('rating-distribution')
      .closest('.col-span-full')
    expect(distributionCell).not.toBeNull()
    expect(cards[0].querySelector('.sm\\:col-span-2')).toBeNull()
  })

  it('renders a three-creator comparison', async () => {
    serveHook(
      baseHook({
        data: makeResponse({
          comparisons: {
            'creator:1': makeItem({ canonical_creator_key: 'creator:1', display_name: 'Creator One' }),
            'creator:2': makeItem({ canonical_creator_key: 'creator:2', display_name: 'Creator Two' }),
            'creator:3': makeItem({ canonical_creator_key: 'creator:3', display_name: 'Creator Three' }),
          },
        }),
      }),
    )

    await renderAt('creator:1,creator:2,creator:3')

    expect(screen.getByText('Comparing 3 creators')).toBeInTheDocument()
    expect(screen.getAllByTestId('creator-comparison-card')).toHaveLength(3)
  })
})

function makeDrilldown(metricType: string, creatorKey: string): CreatorMetricDrilldown {
  return {
    metric_type: metricType,
    creator_key: creatorKey,
    calculation: {
      formula: `${metricType} evidence adds up`,
      numerator: '4 rating points',
      denominator: '1 rated issue',
      percentage: '4.0★',
    },
    total_count: 1,
    included_issues: [
      {
        issue_id: 101,
        thread_id: 1,
        thread_title: 'Saga',
        issue_number: '1',
        status: 'read',
        effective_rating: 4,
        effective_rating_source: null,
        effective_rating_timestamp: null,
        creator_roles: ['writer'],
        exclusion_reason: null,
      },
    ],
    excluded_issues: [],
    pagination: { page: 1, page_size: 50, next_page_token: null, total_pages: 1 },
  }
}

// Issue #3460: every headline metric, distribution bucket, role and series
// rating must open the evidence view for the metric it displays. These tests
// click one control of each type and prove the drilldown fetch is bound to the
// right creator, metric type and filter parameters.
describe('CreatorComparisonPage metric evidence views (#3460)', () => {
  beforeEach(async () => {
    serveHook(
      baseHook({
        data: makeResponse({
          comparisons: {
            'creator:7': makeItem({
              canonical_creator_key: 'creator:7',
              display_name: 'Brian K. Vaughan',
              rating_distribution: { '5': 2 },
            }),
            'creator:12': makeItem({
              canonical_creator_key: 'creator:12',
              display_name: 'Steve McNiven',
              average_rating: 3.8,
              median_rating: 4,
              ratings_count: 5,
              rating_distribution: { '4': 5 },
              top_rating_rate: 0.2,
              role_stats: [{ role: 'artist', issue_count: 5, rated_issue_count: 5, average_rating: 3.8 }],
              strongest_series: [
                { thread_id: 2, thread_title: 'Old Man Logan', issue_count: 5, rated_issue_count: 5, average_rating: 3.5 },
              ],
            }),
          },
        }),
      }),
    )
    await renderAt('creator:7,creator:12')
  })

  it('opens the average rating evidence view', async () => {
    fireEvent.click(screen.getByRole('button', { name: 'Average 4.5 out of 5 from 4 ratings' }))

    expect(await screen.findByText('average-rating evidence adds up')).toBeInTheDocument()
    expect(drilldownCalls().at(-1)?.path).toContain('/creators/creator:7/metrics/average-rating')
  })

  it('opens the median rating evidence view', async () => {
    fireEvent.click(screen.getByRole('button', { name: 'Median 4.5 out of 5' }))

    expect(await screen.findByText('median-rating evidence adds up')).toBeInTheDocument()
    expect(drilldownCalls().at(-1)?.path).toContain('/creators/creator:7/metrics/median-rating')
  })

  it('opens the distribution bucket evidence view with the bucket filter', async () => {
    fireEvent.click(screen.getByRole('button', { name: 'View the 2 issues rated 5★' }))

    expect(await screen.findByText('rating-distribution evidence adds up')).toBeInTheDocument()
    await waitFor(() =>
      expect(drilldownCalls().at(-1)?.query.rating_value).toEqual(['5']),
    )
  })

  it('opens the role evidence view with the role filter', async () => {
    fireEvent.click(screen.getByRole('button', { name: 'writer' }))

    expect(await screen.findByText('role-stats evidence adds up')).toBeInTheDocument()
    await waitFor(() =>
      expect(drilldownCalls().at(-1)?.query.role).toEqual(['writer']),
    )
  })

  it('opens the series evidence view with the series filter', async () => {
    fireEvent.click(screen.getByRole('button', { name: 'Average 4.7 out of 5' }))

    expect(await screen.findByText('series-stats evidence adds up')).toBeInTheDocument()
    await waitFor(() =>
      expect(drilldownCalls().at(-1)?.query.series_key).toEqual(['thread:1']),
    )
  })
})

describe('CreatorComparisonPage duplicate and unknown keys (#4208)', () => {
  async function renderTwoResolved(keysQuery: string) {
    serveHook(
      baseHook({
        data: makeResponse({
          comparisons: {
            'creator:7': makeItem({ canonical_creator_key: 'creator:7', display_name: 'Brian K. Vaughan' }),
            'creator:12': makeItem({ canonical_creator_key: 'creator:12', display_name: 'Steve McNiven' }),
          },
        }),
      }),
    )
    return await renderWithCreatorsList(keysQuery)
  }

  it('collapses duplicate keys before fetching so a repeated identity still compares', async () => {
    await renderTwoResolved('creator:7,creator:7,creator:12,creator:12')

    expect(comparisonCalls()[0]?.query.keys).toEqual(['creator:12,creator:7'])
    expect(screen.getByText('Comparing 2 creators')).toBeInTheDocument()
    expect(screen.queryByText(/Select 2 to 4 creators/)).not.toBeInTheDocument()
  })

  it('compares the valid creators and names the unknown key instead of blanking', async () => {
    serveHook(
      baseHook({
        data: makeResponse({
          comparisons: {
            'creator:7': makeItem({ canonical_creator_key: 'creator:7', display_name: 'Brian K. Vaughan' }),
          },
        }),
      }),
    )

    await renderAt('creator:7,creator:7,creator:99999999')

    expect(new Set((comparisonCalls()[0]?.query.keys?.[0] ?? '').split(','))).toEqual(new Set(['creator:7', 'creator:99999999']))
    expect(screen.getByText('Comparing 1 creator')).toBeInTheDocument()
    const alert = screen.getByRole('alert')
    expect(alert).toHaveTextContent('One or more requested creators could not be included')
    expect(alert).toHaveTextContent('Unknown or unavailable creator keys: creator:99999999.')
  })

  it('names every unknown key when none of them resolve', async () => {
    serveHook(baseHook({ data: makeResponse() }))

    await renderAt('creator:99999999,creator:88888888')

    expect(
      screen.getByText(/None of the selected creators are available in your library/),
    ).toBeInTheDocument()
    expect(
      screen.getByText('Unknown or unavailable creator keys: creator:99999999, creator:88888888.'),
    ).toBeInTheDocument()
  })

  it('drops the unknown key from the Change selection round trip', async () => {
    serveHook(
      baseHook({
        data: makeResponse({
          comparisons: {
            'creator:7': makeItem({ canonical_creator_key: 'creator:7', display_name: 'Brian K. Vaughan' }),
          },
        }),
      }),
    )
    await renderWithCreatorsList('creator:7,creator:99999999')

    expect(screen.getByRole('link', { name: 'Change selection' })).toHaveAttribute(
      'href',
      '/creators?keys=creator%3A7',
    )

    fireEvent.click(screen.getByRole('link', { name: 'Change selection' }))

    expect(screen.getByText('Creators list')).toBeInTheDocument()
    expect(currentKeysParam()).toBe('creator:7')
  })

  it('drops the unknown key from the Creators breadcrumb', async () => {
    serveHook(
      baseHook({
        data: makeResponse({
          comparisons: {
            'creator:7': makeItem({ canonical_creator_key: 'creator:7', display_name: 'Brian K. Vaughan' }),
          },
        }),
      }),
    )
    await renderWithCreatorsList('creator:7,creator:99999999')

    fireEvent.click(screen.getByRole('link', { name: 'Creators' }))

    expect(currentKeysParam()).toBe('creator:7')
  })
})

describe('CreatorComparisonPage return paths', () => {
  async function renderResolvedComparison() {
    serveHook(
      baseHook({
        data: makeResponse({
          comparisons: {
            'creator:7': makeItem({ canonical_creator_key: 'creator:7', display_name: 'Brian K. Vaughan' }),
            'creator:12': makeItem({ canonical_creator_key: 'creator:12', display_name: 'Steve McNiven' }),
          },
        }),
      }),
    )
    return await renderWithCreatorsList('creator:7,creator:12')
  }

  it('carries the current identities back through Change selection', async () => {
    await renderResolvedComparison()

    expect(screen.getByRole('link', { name: 'Change selection' })).toHaveAttribute(
      'href',
      '/creators?keys=creator%3A7%2Ccreator%3A12',
    )

    fireEvent.click(screen.getByRole('link', { name: 'Change selection' }))

    expect(screen.getByText('Creators list')).toBeInTheDocument()
    expect(currentKeysParam()).toBe('creator:7,creator:12')
  })

  it('carries the current identities back through Back to Creators when nothing resolved', async () => {
    serveHook(baseHook({ data: makeResponse() }))
    await renderWithCreatorsList('creator:7,creator:12')

    fireEvent.click(screen.getByRole('link', { name: 'Back to Creators' }))

    expect(screen.getByText('Creators list')).toBeInTheDocument()
    expect(currentKeysParam()).toBe('creator:7,creator:12')
  })

  it('carries the current identities back through the Creators breadcrumb', async () => {
    await renderResolvedComparison()

    fireEvent.click(screen.getByRole('link', { name: 'Creators' }))

    expect(screen.getByText('Creators list')).toBeInTheDocument()
    expect(currentKeysParam()).toBe('creator:7,creator:12')
  })

  it('keeps the requested identities on the invalid-input return path', async () => {
    await renderWithCreatorsList('creator:7')

    fireEvent.click(screen.getByRole('link', { name: 'Back to Creators' }))

    expect(screen.getByText('Creators list')).toBeInTheDocument()
    expect(currentKeysParam()).toBe('creator:7')
  })

  it('offers Change selection alongside Back to Creators when the comparison fails', async () => {
    serveHook(baseHook({ isError: true, error: new Error('boom') }))

    await renderWithCreatorsList('creator:7,creator:12')

    fireEvent.click(screen.getByRole('link', { name: 'Change selection' }))

    expect(screen.getByText('Creators list')).toBeInTheDocument()
    expect(currentKeysParam()).toBe('creator:7,creator:12')
  })
})
