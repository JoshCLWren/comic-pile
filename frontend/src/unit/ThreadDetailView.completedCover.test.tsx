import { render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, expect, it, vi } from 'vitest'

import ThreadDetailView from '../pages/ThreadDetailView'
import { ToastProvider } from '../contexts/ToastProvider'
import { queryClient } from '../query/queryClient'
import { useUpdateThread } from '../hooks/useThread'
import { threadsApi } from '../services/api-threads'
import { dependenciesApi } from '../services/api-dependencies'
import { readingBoundariesApi } from '../services/api-reading-boundaries'
import { issuesApi } from '../services/api-issues'
import { tagsApi } from '../services/api-tags'
import { issueCardsApi } from '../services/issueCardsApi'

const routeParams = { id: '1' }

interface LocationState {
  search?: string
  state?: { openEditModal?: boolean }
  key?: string
}

const locationState: LocationState = { state: undefined, key: 'initial' }
vi.mock('react-router-dom', async () => {
  const actual = await vi.importActual<typeof import('react-router-dom')>('react-router-dom')
  return {
    ...actual,
    useNavigate: () => vi.fn(),
    useParams: () => routeParams,
    useLocation: () => ({
      pathname: `/thread/${routeParams.id}`,
      search: locationState.search ?? '',
      hash: '',
      state: locationState.state,
      key: locationState.key ?? 'initial',
    }),
  }
})
vi.mock('../hooks/useThread', async () => {
  const actual = await vi.importActual<typeof import('../hooks/useThread')>('../hooks/useThread')
  return { ...actual, useUpdateThread: vi.fn() }
})
vi.mock('../services/api-threads', () => ({
  threadsApi: { get: vi.fn(), update: vi.fn() },
}))
vi.mock('../services/api-dependencies', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../services/api-dependencies')>()
  return {
    ...actual,
    dependenciesApi: {
      getBatchBlockingInfo: vi.fn().mockResolvedValue({
        threads: { 1: { is_blocked: false, blocking_reasons: [], blocking_dependencies: [] } },
      }),
      getIssueDependencies: vi.fn().mockResolvedValue({ incoming: [], outgoing: [] }),
      getConnectedThreads: vi.fn().mockResolvedValue({ connected_threads: [] }),
    },
  }
})
vi.mock('../services/api-reading-boundaries', () => ({ readingBoundariesApi: { batch: vi.fn() } }))
vi.mock('../services/api-issues', () => ({ issuesApi: { list: vi.fn(), listCreators: vi.fn() } }))
vi.mock('../services/api-tags', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../services/api-tags')>()
  return {
    ...actual,
    tagsApi: {
      list: vi.fn().mockResolvedValue({ tags: [] }),
      effectiveForIssue: vi.fn().mockResolvedValue({
        target_type: 'Issue', target_id: 0, direct_tags: [], effective_tags: [],
      }),
      effectiveForThread: vi.fn().mockResolvedValue({
        target_type: 'Thread', target_id: 1, direct_tags: [], effective_tags: [],
      }),
      effectiveForPlan: vi.fn().mockResolvedValue({
        target_type: 'ContinuityPlan', target_id: 0, direct_tags: [], effective_tags: [],
      }),
      threadIssuesEffective: vi.fn().mockResolvedValue({ thread_id: 1, issues: [] }),
      bulkAssign: vi.fn(),
      bulkUnassign: vi.fn(),
    },
  }
})

function renderPage() {
  return render(
    <MemoryRouter>
      <ToastProvider>
        <ThreadDetailView />
      </ToastProvider>
    </MemoryRouter>,
  )
}

beforeEach(() => {
  queryClient.clear()
  locationState.state = undefined
  locationState.search = undefined
  locationState.key = 'initial'
  // SAFETY: partial mutation mock; this test does not exercise thread updates.
  vi.mocked(useUpdateThread).mockReturnValue({ mutate: vi.fn(), isPending: false } as never)
  vi.mocked(threadsApi.get).mockReset()
  vi.mocked(issuesApi.list).mockReset()
  vi.mocked(issuesApi.listCreators).mockReset()
  vi.mocked(issuesApi.listCreators).mockResolvedValue({ thread_id: 1, issues: [] })
  vi.mocked(dependenciesApi.getBatchBlockingInfo).mockReset()
  vi.mocked(dependenciesApi.getBatchBlockingInfo).mockResolvedValue({
    threads: { 1: { is_blocked: false, blocking_reasons: [], blocking_dependencies: [] } },
  })
  vi.mocked(readingBoundariesApi.batch).mockReset()
  vi.mocked(tagsApi.threadIssuesEffective).mockReset()
  vi.mocked(tagsApi.threadIssuesEffective).mockResolvedValue({ thread_id: 1, issues: [] })
})

const completedThread = {
  id: 1,
  title: 'Supreme: The New Adventures',
  issues_remaining: 0,
  queue_position: 1,
  status: 'completed',
  total_issues: 6,
  next_unread_issue_number: null,
  notes: null,
  last_rating: null,
}

const completedBoundary = {
  evaluator: 'enabled',
  threads: {
    1: {
      thread_id: 1,
      state: 'available',
      summary: 'No unread issues remain.',
      blockers: [],
      next: null,
    },
  },
}

function mockCompletedSeriesCoverData(
  options: { issueIds?: number[]; covers?: Record<number, string | null> } = {},
) {
  const issueIds = options.issueIds ?? [43, 48]
  const covers = options.covers ?? {}
  // SAFETY: partial thread fixture; the view only reads these fields for this render.
  vi.mocked(threadsApi.get).mockResolvedValue(completedThread as never)
  // SAFETY: partial boundary batch fixture; only this thread's next/summary fields are read.
  vi.mocked(readingBoundariesApi.batch).mockResolvedValue(completedBoundary as never)
  vi.mocked(issuesApi.list).mockResolvedValue({
    issues: issueIds.map((id) => ({
      id,
      thread_id: 1,
      issue_number: String(id),
      status: 'read',
      read_at: '2026-01-01T00:00:00Z',
      created_at: 'now',
    })),
    next_page_token: null,
    total_count: issueIds.length,
    page_size: 100,
  })
  return vi.spyOn(issueCardsApi, 'fetchCards').mockImplementation(async (ids) =>
    ids.map((id) => ({
      issue_id: id,
      thread_id: 1,
      thread_title: 'Supreme: The New Adventures',
      issue_number: String(id),
      status: 'read',
      rating: null,
      mapping_state: 'confirmed',
      has_confirmed_identity: true,
      cover_image_url: id in covers ? covers[id] : `https://cdn.example/${id}.jpg`,
    })),
  )
}

it('shows a series cover for a completed thread when no next issue exists (#6209)', async () => {
  // SAFETY: partial thread fixture; the view only reads these fields for this render.
  vi.mocked(threadsApi.get).mockResolvedValue({
    id: 1,
    title: 'Supreme: The New Adventures',
    issues_remaining: 0,
    queue_position: 1,
    status: 'completed',
    total_issues: 6,
    next_unread_issue_number: null,
    notes: null,
    last_rating: null,
  } as never)
  // SAFETY: partial boundary batch fixture; only this thread's next/summary fields are read.
  vi.mocked(readingBoundariesApi.batch).mockResolvedValue({
    evaluator: 'enabled',
    threads: {
      1: {
        thread_id: 1,
        state: 'available',
        summary: 'No unread issues remain.',
        blockers: [],
        next: null,
      },
    },
  } as never)
  vi.mocked(issuesApi.list).mockResolvedValue({
    issues: [
      { id: 43, thread_id: 1, issue_number: '43', status: 'read', read_at: '2026-01-01T00:00:00Z', created_at: 'now' },
      { id: 48, thread_id: 1, issue_number: '48', status: 'read', read_at: '2026-01-02T00:00:00Z', created_at: 'now' },
    ],
    next_page_token: null,
    total_count: 6,
    page_size: 100,
  })
  const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards').mockImplementation(async (ids) =>
    ids.map((id) => ({
      issue_id: id,
      thread_id: 1,
      thread_title: 'Supreme: The New Adventures',
      issue_number: String(id),
      status: 'read',
      rating: null,
      mapping_state: 'confirmed',
      has_confirmed_identity: true,
      cover_image_url: `https://cdn.example/${id}.jpg`,
    })),
  )

  try {
    renderPage()

    await waitFor(() => expect(issuesApi.list).toHaveBeenCalled())
    await waitFor(() => expect(fetchCards).toHaveBeenCalled())
    await waitFor(() => expect(screen.queryByTestId('series-detail-hero-cover-placeholder')).not.toBeInTheDocument())
    expect(screen.getByRole('img', { name: 'Supreme: The New Adventures series cover' })).toHaveAttribute(
      'src',
      'https://cdn.example/43.jpg',
    )
  } finally {
    fetchCards.mockRestore()
  }
})

it('falls back to a later issue cover when the first issue has none (#6209)', async () => {
  const fetchCards = mockCompletedSeriesCoverData({ covers: { 43: null } })

  try {
    renderPage()

    await waitFor(() => expect(fetchCards).toHaveBeenCalled())
    await waitFor(() =>
      expect(screen.getByRole('img', { name: 'Supreme: The New Adventures series cover' })).toHaveAttribute(
        'src',
        'https://cdn.example/48.jpg',
      ),
    )
    expect(screen.queryByTestId('series-detail-hero-cover-placeholder')).not.toBeInTheDocument()
  } finally {
    fetchCards.mockRestore()
  }
})

it('keeps NO COVER only when no issue cover resolves (#6209)', async () => {
  const fetchCards = mockCompletedSeriesCoverData({ covers: { 43: null, 48: null } })

  try {
    renderPage()

    await waitFor(() => expect(fetchCards).toHaveBeenCalled())
    await waitFor(() => expect(screen.getByTestId('series-detail-hero-cover-placeholder')).toBeInTheDocument())
    expect(screen.queryByRole('img', { name: 'Supreme: The New Adventures series cover' })).not.toBeInTheDocument()
  } finally {
    fetchCards.mockRestore()
  }
})

it('keeps the next boundary issue cover for an in-progress series (#6033/#6209)', async () => {
  // SAFETY: partial thread fixture; the view only reads these fields for this render.
  vi.mocked(threadsApi.get).mockResolvedValue({
    ...completedThread,
    status: 'active',
    issues_remaining: 1,
    next_unread_issue_number: '63',
  } as never)
  // SAFETY: partial boundary batch fixture; only this thread's next/summary fields are read.
  vi.mocked(readingBoundariesApi.batch).mockResolvedValue({
    evaluator: 'enabled',
    threads: {
      1: {
        thread_id: 1,
        state: 'available',
        summary: 'Next issue #63',
        blockers: [],
        next: { issue: { issue_id: 63 } },
      },
    },
  } as never)
  const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards').mockImplementation(async (ids) =>
    ids.map((id) => ({
      issue_id: id,
      thread_id: 1,
      thread_title: 'Supreme: The New Adventures',
      issue_number: String(id),
      status: 'unread',
      rating: null,
      mapping_state: 'confirmed',
      has_confirmed_identity: true,
      cover_image_url: `https://cdn.example/${id}.jpg`,
    })),
  )

  try {
    renderPage()

    await waitFor(() =>
      expect(screen.getByRole('img', { name: 'Supreme: The New Adventures series cover' })).toHaveAttribute(
        'src',
        'https://cdn.example/63.jpg',
      ),
    )
    expect(fetchCards).toHaveBeenCalledWith([63])
  } finally {
    fetchCards.mockRestore()
  }
})
