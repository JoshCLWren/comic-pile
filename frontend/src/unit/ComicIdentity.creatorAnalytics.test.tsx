import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import { affinityInsufficientHistory } from './affinityFixtures'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'
import type { ReactElement, ReactNode } from 'react'
import { createToastSpy } from './toastSpy'
import { ToastContextSpy } from './toastTestHarness'
import type { ComicVineIssueIntelligence } from '../services/api-comicvine'
import type { IssueCard } from '../services/issueCardsApi'
import { ComicIdentity } from '../pages/RollPage/components/ComicIdentity'
import { queryClient } from '../query/queryClient'
import {
  creatorDetailResponse,
  summariesResponse,
  teamChemistryResponse,
  teamPair,
} from './creatorRollAnalyticsFixtures'

const toast = createToastSpy()

function ToastWrapper({ children }: { children: ReactNode }) {
  return <ToastContextSpy value={toast}>{children}</ToastContextSpy>
}

function renderWithToast(ui: ReactElement) {
  return render(ui, { wrapper: ToastWrapper })
}


function baseIntelligence(overrides: Partial<ComicVineIssueIntelligence> = {}): ComicVineIssueIntelligence {
  return {
    comicvine_issue_id: '999',
    comicvine_url: null,
    series_name: 'Test Series',
    series_id: 1,
    issue_number: '1',
    name: 'Issue One',
    description: null,
    image_url: null,
    cover_date: null,
    store_date: null,
    creators: [],
    story_arcs: [],
    metadata_status: 'complete',
    ...overrides,
  }
}

let transport: ReadingListTransport
let servedIntelligence: ComicVineIssueIntelligence | null
let servedSummaries: ReturnType<typeof summariesResponse>
let summariesQueue: Array<LedgerResponse | Promise<LedgerResponse>>
let servedDetail: ReturnType<typeof creatorDetailResponse>
let servedCards: IssueCard[]
let servedChemistry: ReturnType<typeof teamChemistryResponse>

function summariesCalls() {
  return transport.calls('GET /api/v2/creators/summaries')
}

function summariesKeys(index: number): string[] {
  return (summariesCalls()[index]?.query.keys?.[0] ?? '').split(',').filter(Boolean)
}

function heldLedger<T>() {
  let resolveFn!: (value: { data: T }) => void
  const promise = new Promise<LedgerResponse>((resolve) => { resolveFn = resolve })
  return { promise, resolve: (data: T) => resolveFn({ data }) }
}

describe('ComicIdentity creator analytics (issues #2029, #5998)', () => {
  beforeEach(() => {
    servedIntelligence = null
    servedSummaries = summariesResponse({})
    summariesQueue = []
    servedDetail = creatorDetailResponse()
    servedCards = []
    servedChemistry = teamChemistryResponse()
    queryClient.clear()
    const handlers: HandlerMap = {
      'GET /api/v2/issues/1/comicvine': () => ({ data: servedIntelligence }),
      'GET /api/v2/issues/1/affinity': () => ({ data: affinityInsufficientHistory(1) }),
      'GET /api/v2/creators/summaries': () =>
        (summariesQueue.length > 0 ? summariesQueue.shift()! : { data: servedSummaries }),
      'GET /api/v2/creators/creator%3A800': () => ({ data: servedDetail }),
      'GET /api/v2/creators/team-chemistry': () => ({ data: servedChemistry }),
      'GET /api/v2/reading-orders/': () => ({ data: { reading_orders: [] } }),
      'POST /api/v2/issues/cards': (request) => {
        const body = jsonBody<{ issue_ids: number[] }>(request)
        return {
          data: { items: servedCards.filter((card) => body.issue_ids.includes(card.issue_id)) },
        }
      },
    }
    transport = installReadingListTransport(handlers)
  })

  afterEach(() => {
    const unhandled = transport.ledger.unhandled()
    transport.restore()
    expect(unhandled).toEqual([])
  })

  function renderIdentity(issueId = 1) {
    return renderWithToast(
      <MemoryRouter>
        <QueryClientProvider client={queryClient}>
          <ComicIdentity issueId={issueId} />
        </QueryClientProvider>
      </MemoryRouter>,
    )
  }

  it('shows personal average + rated sample size when ratings exist', async () => {
    servedIntelligence = (baseIntelligence({
      creators: [
        { creator_id: 123, name: 'Grant Morrison', roles: ['writer'] },
      ],
    }))
    servedSummaries = (summariesResponse({
      'creator:123': { display_name: 'Grant Morrison', average_rating: 4.3, ratings_count: 17, upcoming_count: 9 },
    }, { ratings_complete: true, upcoming_complete: true }))

    renderIdentity()
    await waitFor(() => expect(screen.getByTestId('creator-row')).toBeInTheDocument())

    await waitFor(() => expect(summariesCalls()).toHaveLength(1))
    expect(summariesKeys(0)).toEqual(['creator:123'])

    await waitFor(() => expect(screen.getByText('Grant Morrison')).toBeInTheDocument())
    expect(screen.getByText('4.3')).toBeInTheDocument()
    expect(screen.getByText('★', { selector: 'span' }) || screen.getByLabelText(/Average rating 4\.3/)).toBeTruthy()
    expect(screen.getByLabelText(/Average rating 4\.3 out of 5 from 17 ratings/)).toBeInTheDocument()
    expect(screen.getByText('17 rated')).toBeInTheDocument()
    expect(screen.getByText('9 unread')).toBeInTheDocument()
  })

  it('never shows 0★ for zero-rated creators', async () => {
    servedIntelligence = (baseIntelligence({
      creators: [{ creator_id: 10, name: 'New Creator', roles: ['artist'] }],
    }))
    servedSummaries = (summariesResponse({
      'creator:10': { display_name: 'New Creator', average_rating: null, ratings_count: 0, upcoming_count: 2 },
    }))

    renderIdentity()
    await waitFor(() => expect(summariesCalls().length).toBeGreaterThan(0))

    await waitFor(() => expect(screen.getByText('0 rated')).toBeInTheDocument())
    expect(screen.queryByLabelText(/Average rating/)).not.toBeInTheDocument()
    expect(screen.queryByText('★ 0')).not.toBeInTheDocument()
    expect(screen.queryByText('0★')).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /Show other comics rated by New Creator/ })).not.toBeInTheDocument()
  })

  it('uses one bounded batch request for multiple stable creators, no per-creator fan-out', async () => {
    servedIntelligence = (baseIntelligence({
      creators: [
        { creator_id: 1, name: 'A One', roles: ['writer'] },
        { creator_id: 2, name: 'B Two', roles: ['artist'] },
        { creator_id: 3, name: 'C Three', roles: ['inker'] },
      ],
    }))
    servedSummaries = (summariesResponse({
      'creator:1': { display_name: 'A One', average_rating: 4.0, ratings_count: 5, upcoming_count: 1 },
      'creator:2': { display_name: 'B Two', average_rating: null, ratings_count: 0, upcoming_count: 0 },
      'creator:3': { display_name: 'C Three', average_rating: 3.5, ratings_count: 2, upcoming_count: 3 },
    }))

    renderIdentity()
    await waitFor(() => expect(summariesCalls()).toHaveLength(1))
    expect(summariesKeys(0)).toEqual(expect.arrayContaining(['creator:1', 'creator:2', 'creator:3']))
    expect(summariesKeys(0)).toHaveLength(3)

    await waitFor(() => expect(screen.getAllByTestId('creator-row').length).toBe(3))
  })

  it('complete unread counts are shown only when upcoming_complete is true', async () => {
    servedIntelligence = (baseIntelligence({
      creators: [{ creator_id: 77, name: 'Writer A', roles: ['writer'] }],
    }))
    servedSummaries = (summariesResponse({
      'creator:77': { display_name: 'Writer A', average_rating: 4.1, ratings_count: 4, upcoming_count: 9 },
    }, { upcoming_complete: true }))

    renderIdentity()
    await waitFor(() => expect(screen.getByText('9 unread')).toBeInTheDocument())
  })

  it('partial upcoming coverage shows 9+ unread with accessible label', async () => {
    servedIntelligence = (baseIntelligence({
      creators: [{ creator_id: 88, name: 'Artist B', roles: ['penciler'] }],
    }))
    servedSummaries = (summariesResponse({
      'creator:88': { display_name: 'Artist B', average_rating: 4.2, ratings_count: 3, upcoming_count: 9 },
    }, { upcoming_complete: false }))

    renderIdentity()
    await waitFor(() => expect(screen.getByText('9+ unread')).toBeInTheDocument())
    expect(screen.getByLabelText('At least 9 unread, partial coverage')).toBeInTheDocument()
    expect(screen.queryByText('9 unread')).not.toBeInTheDocument()
  })

  it('partial rating coverage is represented honestly with + and accessible text', async () => {
    servedIntelligence = (baseIntelligence({
      creators: [{ creator_id: 91, name: 'Writer C', roles: ['writer'] }],
    }))
    servedSummaries = (summariesResponse({
      'creator:91': { display_name: 'Writer C', average_rating: 3.8, ratings_count: 17, upcoming_count: 2 },
    }, { ratings_complete: false, upcoming_complete: true }))

    renderIdentity()
    await waitFor(() => expect(screen.getByLabelText(/partial coverage — lower bound/)).toBeInTheDocument())
    expect(screen.getByText('17+ rated')).toBeInTheDocument()
    expect(screen.getByLabelText(/Average rating 3\.8.*partial coverage/)).toBeInTheDocument()
  })

  it('partial read-unrated coverage is a labelled lower bound, not an exact count', async () => {
    servedIntelligence = (baseIntelligence({
      creators: [{ creator_id: 92, name: 'Writer D', roles: ['writer'] }],
    }))
    servedSummaries = (summariesResponse({
      'creator:92': {
        display_name: 'Writer D',
        average_rating: 4.1,
        ratings_count: 3,
        read_unrated_count: 4,
        upcoming_count: 0,
      },
    }, { read_unrated_complete: false }))

    renderIdentity()
    await waitFor(() => expect(screen.getByText('4+ read, unrated')).toBeInTheDocument())
    expect(screen.getByLabelText('At least 4 read, unrated, partial coverage')).toBeInTheDocument()
    expect(screen.queryByText('4 read, unrated')).not.toBeInTheDocument()
  })

  it('creators without stable ID render name/roles without guessed analytics lookup', async () => {
    servedIntelligence = (baseIntelligence({
      creators: [
        { creator_id: 100, name: 'Stable One', roles: ['writer'] },
        { creator_id: null, name: 'Unknown ID', roles: ['cover'] },
        { creator_id: null, name: 'No ID Field', roles: ['writer'] },
      ],
    }))
    servedSummaries = (summariesResponse({
      'creator:100': { display_name: 'Stable One', average_rating: 4.5, ratings_count: 2, upcoming_count: 1 },
    }))

    renderIdentity()
    await waitFor(() => expect(summariesKeys(0)).toEqual(['creator:100']))
    expect(summariesKeys(0)).not.toContain('creator:null')
    expect(summariesKeys(0)).toHaveLength(1)

    await waitFor(() => expect(screen.getByText('Unknown ID')).toBeInTheDocument())
    expect(screen.getByText('No ID Field')).toBeInTheDocument()

    const rows = screen.getAllByTestId('creator-row')
    const unknownRow = rows.find((row) => within(row).queryByText('Unknown ID'))
    expect(unknownRow).toBeTruthy()
    expect(within(unknownRow!).queryByText(/rated/)).toBeNull()
    expect(within(unknownRow!).queryByText(/unread/)).toBeNull()
  })

  it('does not block creator names while analytics are loading', async () => {
    const heldSummaries = heldLedger<ReturnType<typeof summariesResponse>>()
    servedIntelligence = (baseIntelligence({
      creators: [{ creator_id: 200, name: 'Loading Creator', roles: ['writer'] }],
    }))
    summariesQueue.push(heldSummaries.promise)

    renderIdentity()
    await waitFor(() => expect(screen.getByText('Loading Creator')).toBeInTheDocument())
    // Scoped to the creator row: the affinity panel's estimate copy (#7023)
    // legitimately mentions rated comics elsewhere on the surface.
    expect(within(screen.getByTestId('creator-row')).queryByText(/rated/)).not.toBeInTheDocument()

    heldSummaries.resolve(summariesResponse({
      'creator:200': { display_name: 'Loading Creator', average_rating: 4.0, ratings_count: 1, upcoming_count: 0 },
    }))
    await waitFor(() => expect(screen.getByText('1 rated')).toBeInTheDocument())
  })

  it('retains creator list on analytics failure without error wall', async () => {
    servedIntelligence = (baseIntelligence({
      creators: [{ creator_id: 300, name: 'Fail Creator', roles: ['writer'] }],
    }))
    summariesQueue.push({ status: 500, data: { detail: 'network failure' } })

    renderIdentity()
    await waitFor(() => expect(screen.getByText('Fail Creator')).toBeInTheDocument())
    await waitFor(() => expect(summariesCalls().length).toBeGreaterThan(0))

    expect(screen.queryByText(/Failed to load/)).not.toBeInTheDocument()
    expect(screen.queryByText(/Error/)).not.toBeInTheDocument()
    expect(within(screen.getByTestId('creator-row')).queryByText(/rated/)).not.toBeInTheDocument()
  })

  it('long creator names/roles/stats wrap without horizontal overflow', async () => {
    servedIntelligence = (baseIntelligence({
      creators: [{
        creator_id: 400,
        name: 'A Very Long Creator Name That Should Wrap And Not Cause Horizontal Overflow On Narrow Mobile Viewports',
        roles: ['writer', 'penciler', 'inker', 'colorist with a remarkably long role description'],
      }],
    }))
    servedSummaries = (summariesResponse({
      'creator:400': { display_name: 'Long Creator', average_rating: 4.321, ratings_count: 12, upcoming_count: 5 },
    }))

    const { container } = renderIdentity()
    await waitFor(() => expect(screen.getByText(/A Very Long Creator Name/)).toBeInTheDocument())

    const row = screen.getByTestId('creator-row')
    expect(row.className).toContain('flex-wrap')
    expect(row.className).toContain('break-words')
    expect(row.className).toContain('min-w-0')
    // Parent list should not have overflow-x clipping hidden approach that forces scroll
    const list = container.querySelector('#creators-list')
    expect(list).not.toBeNull()
    // No inline style that forces single line
    expect(row.className).not.toContain('whitespace-nowrap')
    expect(row.className).not.toContain('overflow-x-auto')
  })

  it('preserves rating precision without rounding away distinctions', async () => {
    servedIntelligence = (baseIntelligence({
      creators: [{ creator_id: 500, name: 'Precise Creator', roles: ['writer'] }],
    }))
    servedSummaries = (summariesResponse({
      'creator:500': { display_name: 'Precise Creator', average_rating: 4.33, ratings_count: 3, upcoming_count: 0 },
    }))
    renderIdentity()
    await waitFor(() => expect(screen.getByText('4.33')).toBeInTheDocument())
  })

  it('does not render 0+ unread when upcoming partial but count is zero', async () => {
    servedIntelligence = (baseIntelligence({
      creators: [{ creator_id: 600, name: 'Zero Upcoming', roles: ['writer'] }],
    }))
    servedSummaries = (summariesResponse({
      'creator:600': { display_name: 'Zero Upcoming', average_rating: 4.0, ratings_count: 2, upcoming_count: 0 },
    }, { upcoming_complete: false }))
    renderIdentity()
    await waitFor(() => expect(screen.getByText('Zero Upcoming')).toBeInTheDocument())
    await waitFor(() => expect(summariesCalls().length).toBeGreaterThan(0))
    // Should not show 0+ unread (omit when zero and partial)
    expect(screen.queryByText('0+ unread')).not.toBeInTheDocument()
    expect(screen.queryByText('0 unread')).not.toBeInTheDocument()
  })

  it('links stable creator names to creator detail and shows read-unrated counts', async () => {
    servedIntelligence = (baseIntelligence({
      creators: [{ creator_id: 700, name: 'Linked Creator', roles: ['writer'] }],
    }))
    servedSummaries = ({
      summaries: {
        'creator:700': {
          canonical_creator_key: 'creator:700',
          display_name: 'Linked Creator',
          normalized_roles: ['writer'],
          average_rating: 4.0,
          ratings_count: 2,
          read_unrated_count: 3,
          upcoming_count: 1,
        },
      },
      coverage: {
        rated_issues_total: 2,
        rated_issues_with_creator_metadata: 2,
        ratings_complete: true,
        read_unrated_issues_total: 3,
        read_unrated_issues_with_creator_metadata: 3,
        read_unrated_complete: true,
        unread_issues_total: 1,
        unread_issues_with_creator_metadata: 1,
        upcoming_complete: true,
      },
    })

    renderIdentity()
    const link = await screen.findByRole('link', { name: 'View creator Linked Creator' })
    expect(link).toHaveAttribute('href', '/creators/creator%3A700')
    expect(screen.getByText('3 read, unrated')).toBeInTheDocument()
  })

  it('loads highest-rated other comics on demand, excludes current issue, and uses bounded detail fetch', async () => {
    const user = userEvent.setup()
    servedIntelligence = (baseIntelligence({
      comicvine_issue_id: '999',
      creators: [{ creator_id: 800, name: 'Top Rated', roles: ['writer'] }],
    }))
    servedSummaries = (summariesResponse({
      'creator:800': { display_name: 'Top Rated', average_rating: 4.5, ratings_count: 4, upcoming_count: 0 },
    }))
    servedDetail = (creatorDetailResponse({
      highestRatedIssues: [
        { issue_id: 1, issue_number: '1', thread_id: 10, thread_title: 'Current Series', effective_rating: 5.0, roles: ['writer'], sort_key: '1' },
        { issue_id: 2, issue_number: '2', thread_id: 10, thread_title: 'Other Series A', effective_rating: 4.5, roles: ['writer'], sort_key: '2' },
        { issue_id: 3, issue_number: '7', thread_id: 11, thread_title: 'Other Series B', effective_rating: 4.0, roles: ['writer'], sort_key: '3' },
        { issue_id: 3, issue_number: '7', thread_id: 11, thread_title: 'Duplicate Row', effective_rating: 3.0, roles: ['writer'], sort_key: '4' },
      ],
    }))
    servedCards = ([
      { issue_id: 2, thread_id: 10, thread_title: 'Other Series A', issue_number: '2', status: 'read', rating: 4.5, mapping_state: 'confirmed', has_confirmed_identity: true, cover_image_url: 'https://example.test/c2.jpg' },
      { issue_id: 3, thread_id: 11, thread_title: 'Other Series B', issue_number: '7', status: 'read', rating: 4.0, mapping_state: 'confirmed', has_confirmed_identity: true, cover_image_url: 'https://example.test/c3.jpg' },
    ])

    renderIdentity(1)
    await screen.findByText('Top Rated')
    expect(transport.calls('GET /api/v2/creators/creator%3A800')).toEqual([])

    await user.click(screen.getByRole('button', { name: 'Show other comics rated by Top Rated' }))

    await waitFor(() => expect(transport.calls('GET /api/v2/creators/creator%3A800')).toHaveLength(1))
    expect(transport.calls('GET /api/v2/creators/creator%3A800')[0]?.query.limit).toEqual(['1'])
    await waitFor(() => expect(screen.getByText(/Other Series B/)).toBeInTheDocument())
    expect(screen.queryByText('Current Series')).not.toBeInTheDocument() // current issue excluded
    expect(screen.queryByText('Duplicate Row')).not.toBeInTheDocument() // canonical issue deduped
    expect(screen.getByLabelText('Rated 4.5 out of 5')).toBeInTheDocument()
    const detailLinks = screen.getAllByRole('link', { name: 'Open details' })
    expect(detailLinks).toHaveLength(2)
    expect(detailLinks[0]).toHaveAttribute('href', '/thread/10?issue=2#issue-2')
    expect(detailLinks[1]).toHaveAttribute('href', '/thread/11?issue=3#issue-3')
    expect(transport.calls('POST /api/v2/issues/cards').length).toBeGreaterThan(0)
  })

  it('shows qualifying team chemistry on demand for creators on the selected comic', async () => {
    const user = userEvent.setup()
    servedIntelligence = (baseIntelligence({
      creators: [
        { creator_id: 900, name: 'Writer One', roles: ['writer'] },
        { creator_id: 901, name: 'Artist Two', roles: ['artist'] },
      ],
    }))
    servedSummaries = (summariesResponse({
      'creator:900': { display_name: 'Writer One', average_rating: 4.0, ratings_count: 3, upcoming_count: 0 },
      'creator:901': { display_name: 'Artist Two', average_rating: 3.5, ratings_count: 2, upcoming_count: 0 },
    }))
    servedChemistry = (teamChemistryResponse({
      pairs: [
        teamPair({
          pairKey: 'creator:900|creator:901',
          firstKey: 'creator:900',
          firstName: 'Writer One',
          secondKey: 'creator:901',
          secondName: 'Artist Two',
          sharedCount: 4,
          sharedAverage: 4.25,
        }),
        teamPair({
          pairKey: 'creator:900|creator:999',
          firstKey: 'creator:900',
          firstName: 'Writer One',
          secondKey: 'creator:999',
          secondName: 'Other',
          sharedCount: 10,
          sharedAverage: 5.0,
        }),
      ],
    }))

    renderIdentity()
    await screen.findByText('Writer One')
    expect(transport.calls('GET /api/v2/creators/team-chemistry')).toEqual([])

    await user.click(screen.getByRole('button', { name: 'Show collaboration on this issue' }))
    await waitFor(() => expect(transport.calls('GET /api/v2/creators/team-chemistry')).toHaveLength(1))
    expect(await screen.findByText('Writer One + Artist Two')).toBeInTheDocument()
    expect(screen.getByText(/4.25 avg/)).toBeInTheDocument()
    expect(screen.getByText(/4 shared rated issues/)).toBeInTheDocument()
    expect(screen.queryByText('Writer One + Other')).not.toBeInTheDocument()
  })
})
