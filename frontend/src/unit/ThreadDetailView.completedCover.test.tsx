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
import { issueCardsApi, type IssueCard } from '../services/issueCardsApi'
import { tagsApi } from '../services/api-tags'

// #6209: a completed series has no next-unread boundary, so the hero cover must
// fall back to a loaded issue cover. These fixtures own their own mocks so they
// stay independent of the baselined ThreadDetailView.test.tsx suite.

const navigateSpy = vi.fn()
const routeParams = { id: '1' }

interface LocationState {
  state?: { openEditModal?: boolean }
}

const locationState: LocationState = { state: undefined }
vi.mock('react-router-dom', async () => {
  const actual = await vi.importActual<typeof import('react-router-dom')>('react-router-dom')
  return {
    ...actual,
    useNavigate: () => navigateSpy,
    useParams: () => routeParams,
    useLocation: () => ({
      pathname: `/thread/${routeParams.id}`,
      search: '',
      hash: '',
      state: locationState.state,
      key: 'initial',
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
      getBatchBlockingInfo: vi.fn(),
      getIssueDependencies: vi.fn(),
      getConnectedThreads: vi.fn(),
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
      list: vi.fn(),
      effectiveForIssue: vi.fn(),
      effectiveForThread: vi.fn(),
      effectiveForPlan: vi.fn(),
      threadIssuesEffective: vi.fn(),
      bulkAssign: vi.fn(),
      bulkUnassign: vi.fn(),
    },
  }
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

function readIssue(id: number) {
  return {
    id,
    thread_id: 1,
    issue_number: String(id),
    status: 'read' as const,
    read_at: '2026-01-01T00:00:00Z',
    created_at: 'now',
  }
}

function cardFor(issueId: number, coverImageUrl: string | null): IssueCard {
  return {
    issue_id: issueId,
    thread_id: 1,
    thread_title: completedThread.title,
    issue_number: String(issueId),
    status: 'read',
    rating: null,
    mapping_state: 'confirmed',
    has_confirmed_identity: true,
    cover_image_url: coverImageUrl,
  }
}

beforeEach(() => {
  queryClient.clear()
  routeParams.id = '1'
  locationState.state = undefined
  navigateSpy.mockReset()
  // SAFETY: the mocked update hook only exposes the pending flag and mutate
  // callback this view reads; the real hook's query plumbing is not exercised.
  vi.mocked(useUpdateThread).mockReturnValue({ mutate: vi.fn(), isPending: false } as never)
  // SAFETY: the fixture supplies every Thread field ThreadDetailView reads for
  // the completed-series header (identity, counts, status, next issue, notes).
  vi.mocked(threadsApi.get).mockReset().mockResolvedValue(completedThread as never)
  vi.mocked(threadsApi.update).mockReset()
  vi.mocked(readingBoundariesApi.batch).mockReset().mockResolvedValue({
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
  })
  vi.mocked(issuesApi.list).mockReset().mockResolvedValue({
    issues: [readIssue(43), readIssue(48)],
    next_page_token: null,
    total_count: 6,
    page_size: 100,
  })
  vi.mocked(issuesApi.listCreators).mockReset().mockResolvedValue({ thread_id: 1, issues: [] })
  vi.mocked(dependenciesApi.getBatchBlockingInfo).mockReset().mockResolvedValue({
    threads: { 1: { is_blocked: false, blocking_reasons: [], blocking_dependencies: [] } },
  })
  vi.mocked(dependenciesApi.getConnectedThreads).mockReset().mockResolvedValue({
    thread_id: 1,
    connected_threads: [],
  })
  vi.mocked(tagsApi.list).mockReset().mockResolvedValue({ tags: [] })
  vi.mocked(tagsApi.threadIssuesEffective).mockReset().mockResolvedValue({ thread_id: 1, issues: [] })
  vi.mocked(tagsApi.effectiveForIssue).mockReset().mockResolvedValue({
    target_type: 'Issue', target_id: 0, direct_tags: [], effective_tags: [],
  })
  vi.mocked(tagsApi.effectiveForThread).mockReset().mockResolvedValue({
    target_type: 'Thread', target_id: 1, direct_tags: [], effective_tags: [],
  })
  vi.mocked(tagsApi.effectiveForPlan).mockReset().mockResolvedValue({
    target_type: 'ContinuityPlan', target_id: 0, direct_tags: [], effective_tags: [],
  })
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

it('shows a series cover for a completed thread when no next issue exists (#6209)', async () => {
  const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards').mockImplementation(async (ids) =>
    ids.map((id) => cardFor(id, `https://cdn.example/${id}.jpg`)),
  )

  try {
    renderPage()

    // The header enables the issue read even before ISSUES expands, because the
    // completed series has no next-unread boundary to source a cover from.
    await waitFor(() => expect(issuesApi.list).toHaveBeenCalled())
    await waitFor(() => expect(fetchCards).toHaveBeenCalled())
    await waitFor(() =>
      expect(screen.queryByTestId('series-detail-hero-cover-placeholder')).not.toBeInTheDocument(),
    )
    expect(screen.getByRole('img', { name: 'Supreme: The New Adventures series cover' })).toHaveAttribute(
      'src',
      'https://cdn.example/43.jpg',
    )
  } finally {
    fetchCards.mockRestore()
  }
})

it('keeps the NO COVER placeholder when no loaded issue resolves a cover (#6209)', async () => {
  const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards').mockImplementation(async (ids) =>
    ids.map((id) => cardFor(id, null)),
  )

  try {
    renderPage()

    await waitFor(() => expect(issuesApi.list).toHaveBeenCalled())
    await waitFor(() => expect(fetchCards).toHaveBeenCalled())
    await waitFor(() => expect(screen.getByTestId('series-detail-hero-cover-placeholder')).toBeInTheDocument())
    expect(screen.queryByRole('img', { name: 'Supreme: The New Adventures series cover' })).not.toBeInTheDocument()
  } finally {
    fetchCards.mockRestore()
  }
})
