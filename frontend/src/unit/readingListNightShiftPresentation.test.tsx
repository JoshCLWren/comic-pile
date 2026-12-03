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

it('renders saved unattached lists with real covers and one bounded card batch', async () => {
  const lists: CustomCBLListItem[] = [
    { id: 7, name: 'Strict saved list', description: 'Held sequence', mode: 'strict', issue_count: 2, updated_at: '2026-11-29T00:00:00Z' },
    { id: 8, name: 'Loose unattached list', description: null, mode: 'loose', issue_count: 1, updated_at: '2026-11-29T00:00:00Z' },
  ]
  vi.mocked(customCBLApi.list).mockResolvedValue(lists)
  vi.mocked(customCBLApi.getReader).mockImplementation(async (id) =>
    reader({
      list_id: id,
      name: id === 7 ? 'Strict saved list' : 'Loose unattached list',
      mode: id === 7 ? 'strict' : 'loose',
      entries:
        id === 7
          ? [entry(10, 1, { status: 'read', availability: 'read' }), entry(20, 2)]
          : [entry(30, 1)],
    }),
  )
  mount(<ReadingListIndexGallery />)

  expect(await screen.findByRole('link', { name: /Loose unattached list/ })).toBeVisible()
  expect(screen.getByText('Strict order')).toBeVisible()
  expect(screen.getByText('Loose order')).toBeVisible()
  await waitFor(() => expect(issueCardsApi.fetchCards).toHaveBeenCalledExactlyOnceWith([10, 20, 30]))
  expect(screen.getByAltText('Cover for Series 10 #10')).toHaveAttribute('src', coverUrl(10))
  expect(screen.getAllByRole('progressbar')[0]).toHaveAttribute('aria-valuenow', '1')
  expect(screen.getAllByRole('progressbar')[0]).toHaveAttribute('aria-valuemax', '2')
  expect(customCBLApi.getReader).toHaveBeenCalledTimes(2)
})

it('shows a useful empty state when no saved Reading Lists exist', async () => {
  vi.mocked(customCBLApi.list).mockResolvedValue([])
  mount(<ReadingListIndexGallery />)
  expect(await screen.findByText(/No saved Reading Lists yet/)).toBeVisible()
  expect(issueCardsApi.fetchCards).not.toHaveBeenCalled()
})
