import type { ReactNode } from 'react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, expect, it, vi } from 'vitest'
import { ReadingListHero } from '../components/readingLists/ReadingListHero'
import { ReadingListIndexGallery } from '../components/readingLists/ReadingListIndexGallery'
import {
  customCBLApi,
  type CustomCBLListItem,
  type ReadingListReader as ReaderView,
} from '../services/api-custom-cbl'
import { issueCardsApi, type IssueCard } from '../services/issueCardsApi'

vi.mock('../services/api-custom-cbl', () => ({
  customCBLApi: { list: vi.fn(), getReader: vi.fn() },
}))
vi.mock('../services/issueCardsApi', () => ({ issueCardsApi: { fetchCards: vi.fn() } }))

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
  vi.clearAllMocks()
  vi.mocked(issueCardsApi.fetchCards).mockImplementation(async (ids) =>
    ids.map((id) => card(id, `Series ${id}`)),
  )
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

it('renders saved unattached lists from the summary without opening a reader', async () => {
  const lists: CustomCBLListItem[] = [
    {
      id: 7, name: 'Strict saved list', description: 'Held sequence', mode: 'strict',
      issue_count: 2, active_issue_count: 2, read_issue_count: 1,
      cover_issue_ids: [10, 20], updated_at: '2026-11-29T00:00:00Z',
    },
    {
      id: 8, name: 'Loose unattached list', description: null, mode: 'loose',
      issue_count: 1, active_issue_count: 1, read_issue_count: 0,
      cover_issue_ids: [30], updated_at: '2026-11-29T00:00:00Z',
    },
  ]
  vi.mocked(customCBLApi.list).mockResolvedValue(lists)
  mount(<ReadingListIndexGallery />)

  expect(await screen.findByRole('link', { name: /Loose unattached list/ })).toBeVisible()
  expect(screen.getByText('Strict order')).toBeVisible()
  expect(screen.getByText('Loose order')).toBeVisible()
  await waitFor(() => expect(issueCardsApi.fetchCards).toHaveBeenCalledExactlyOnceWith([10, 20, 30]))
  expect(screen.getByAltText('Cover for Series 10 #10')).toHaveAttribute('src', coverUrl(10))
  expect(screen.getAllByRole('progressbar')[0]).toHaveAttribute('aria-valuenow', '1')
  expect(screen.getAllByRole('progressbar')[0]).toHaveAttribute('aria-valuemax', '2')
  expect(customCBLApi.getReader).not.toHaveBeenCalled()
})

it('caps six visible tiles at one bounded card batch of at most 30 distinct covers', async () => {
  const lists: CustomCBLListItem[] = Array.from({ length: 6 }, (_, index) => {
    const start = index * 5 + 1
    return {
      id: 100 + index,
      name: `Bounded list ${index + 1}`,
      description: null,
      mode: 'loose' as const,
      issue_count: 240,
      active_issue_count: 200,
      read_issue_count: index,
      // The sixth tile intentionally overlaps exactly one earlier id.
      cover_issue_ids: index === 5 ? [5, 26, 27, 28, 29] : [start, start + 1, start + 2, start + 3, start + 4],
      updated_at: '2026-12-12T00:00:00Z',
    }
  })
  vi.mocked(customCBLApi.list).mockResolvedValue(lists)
  mount(<ReadingListIndexGallery />)

  expect(await screen.findByRole('link', { name: /Bounded list 6/ })).toBeVisible()
  const expected = [...new Set(lists.flatMap((list) => list.cover_issue_ids ?? []))].sort((a, b) => a - b)
  expect(expected).toHaveLength(29)
  await waitFor(() => expect(issueCardsApi.fetchCards).toHaveBeenCalledExactlyOnceWith(expected))
  expect(customCBLApi.getReader).not.toHaveBeenCalled()
  expect(screen.getByRole('link', { name: /Bounded list 1/ })).toHaveTextContent('0 / 200 read')
})

it('shows a useful empty state when no saved Reading Lists exist', async () => {
  vi.mocked(customCBLApi.list).mockResolvedValue([])
  mount(<ReadingListIndexGallery />)
  expect(await screen.findByText(/No saved Reading Lists yet/)).toBeVisible()
  expect(issueCardsApi.fetchCards).not.toHaveBeenCalled()
  expect(customCBLApi.getReader).not.toHaveBeenCalled()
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
    const populated = position === 7 || position === 8
    return {
      id: 300 + position,
      name,
      description: null,
      mode: position === 7 ? 'strict' : 'loose',
      issue_count: populated ? 2 : 0,
      active_issue_count: populated ? 2 : 0,
      read_issue_count: populated ? 1 : 0,
      cover_issue_ids: position === 7 ? [10, 20] : position === 8 ? [30, 40] : [],
      updated_at: '2026-12-03T00:00:00Z',
    }
  })
}

it('pages and searches the whole saved collection beyond the bounded first summary page', async () => {
  const lists = thirteenLists()
  vi.mocked(customCBLApi.list).mockResolvedValue(lists)
  const user = userEvent.setup()
  mount(<ReadingListIndexGallery />)

  expect(await screen.findByText('13 saved lists')).toBeVisible()
  expect(screen.queryByRole('link', { name: /Gotham Noir CBL/ })).not.toBeInTheDocument()
  expect(customCBLApi.list).toHaveBeenCalledTimes(1)
  expect(customCBLApi.getReader).not.toHaveBeenCalled()
  expect(issueCardsApi.fetchCards).not.toHaveBeenCalled()

  await user.click(screen.getByRole('button', { name: 'Next' }))
  const gotham = await screen.findByRole('link', { name: /Gotham Noir CBL/ })
  expect(within(gotham).getByText('1 / 2 read')).toBeVisible()
  expect(within(gotham).getByRole('progressbar')).toHaveAttribute('aria-valuenow', '1')
  const hellboy = screen.getByRole('link', { name: /Hellboy Omnibus CBL/ })
  expect(within(hellboy).getByText('1 / 2 read')).toBeVisible()
  expect(screen.getByText('Showing 7–12 of 13')).toBeVisible()
  await waitFor(() => expect(issueCardsApi.fetchCards).toHaveBeenCalledExactlyOnceWith([10, 20, 30, 40]))
  expect(customCBLApi.getReader).not.toHaveBeenCalled()

  const search = screen.getByLabelText('Search saved Reading Lists by name')
  await user.type(search, 'hellboy')
  expect(await screen.findByText(/1 of 13 lists match/)).toBeVisible()
  expect(screen.queryByRole('link', { name: /Gotham Noir CBL/ })).not.toBeInTheDocument()
  expect(screen.getByRole('link', { name: /Hellboy Omnibus CBL/ })).toBeVisible()
  expect(screen.getByText('Showing 1–1 of 1')).toBeVisible()
  expect(customCBLApi.list).toHaveBeenCalledTimes(1)
  expect(customCBLApi.getReader).not.toHaveBeenCalled()

  await user.click(screen.getByRole('button', { name: 'Clear search' }))
  expect(await screen.findByText('13 saved lists')).toBeVisible()
  expect(screen.queryByRole('link', { name: /Hellboy Omnibus CBL/ })).not.toBeInTheDocument()
  expect(screen.getAllByRole('link')).toHaveLength(6)
  expect(customCBLApi.getReader).not.toHaveBeenCalled()
})

it('distinguishes a missing summary from all-skipped, empty, and exact progress states', async () => {
  const lists: CustomCBLListItem[] = [
    {
      id: 7, name: 'Legacy payload', description: null, mode: 'strict',
      issue_count: 2, updated_at: '2026-12-03T00:00:00Z',
    },
    {
      id: 8, name: 'All skipped entries', description: null, mode: 'loose',
      issue_count: 2, active_issue_count: 0, read_issue_count: 0,
      cover_issue_ids: [10, 20], updated_at: '2026-12-03T00:00:00Z',
    },
    {
      id: 9, name: 'No issues', description: null, mode: 'loose',
      issue_count: 0, active_issue_count: 0, read_issue_count: 0,
      cover_issue_ids: [], updated_at: '2026-12-03T00:00:00Z',
    },
    {
      id: 10, name: 'Exact progress', description: null, mode: 'loose',
      issue_count: 5, active_issue_count: 3, read_issue_count: 1,
      cover_issue_ids: [10, 20, 30, 40, 50], updated_at: '2026-12-03T00:00:00Z',
    },
  ]
  vi.mocked(customCBLApi.list).mockResolvedValue(lists)
  mount(<ReadingListIndexGallery />)

  const unavailable = await screen.findByRole('link', { name: /Legacy payload/ })
  expect(within(unavailable).getByText('Progress unavailable')).toBeVisible()
  expect(within(unavailable).queryByRole('progressbar')).not.toBeInTheDocument()
  const skipped = screen.getByRole('link', { name: /All skipped entries/ })
  expect(within(skipped).getByText('No active issues')).toBeVisible()
  expect(within(skipped).queryByRole('progressbar')).not.toBeInTheDocument()
  const empty = screen.getByRole('link', { name: /No issues/ })
  expect(within(empty).getByText('No issues yet')).toBeVisible()
  const exact = screen.getByRole('link', { name: /Exact progress/ })
  expect(within(exact).getByText('1 / 3 read')).toBeVisible()
  expect(within(exact).getByRole('progressbar')).toHaveAttribute('aria-valuenow', '1')
  expect(within(exact).getByRole('progressbar')).toHaveAttribute('aria-valuemax', '3')
  expect(customCBLApi.getReader).not.toHaveBeenCalled()
})
