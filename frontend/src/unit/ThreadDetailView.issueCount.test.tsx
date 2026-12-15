import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, expect, it, vi } from 'vitest'
import ThreadDetailView from '../pages/ThreadDetailView'
import { ToastProvider } from '../contexts/ToastProvider'
import { useUpdateThread } from '../hooks/useThread'
import { threadsApi } from '../services/api-threads'
import { dependenciesApi } from '../services/api-dependencies'
import { readingBoundariesApi } from '../services/api-reading-boundaries'
import { issuesApi } from '../services/api-issues'
import { issueCardsApi } from '../services/issueCardsApi'
import { tagsApi } from '../services/api-tags'

const routeParams = { id: '1' }

vi.mock('react-router-dom', async () => {
  const actual = await vi.importActual<typeof import('react-router-dom')>('react-router-dom')
  return { ...actual, useParams: () => routeParams }
})

vi.mock('../hooks/useThread', async () => {
  const actual = await vi.importActual<typeof import('../hooks/useThread')>('../hooks/useThread')
  return { ...actual, useUpdateThread: vi.fn() }
})

vi.mock('../services/api-threads', () => ({ threadsApi: { get: vi.fn(), update: vi.fn() } }))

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
    },
  }
})

const mockedUseUpdateThread = vi.mocked(useUpdateThread)
const mockedThreadsApiGet = vi.mocked(threadsApi.get)
const mockedIssuesApiList = vi.mocked(issuesApi.list)
const mockedIssuesApiListCreators = vi.mocked(issuesApi.listCreators)

beforeEach(() => {
  routeParams.id = '1'
  // SAFETY: the hook mock returns only the fields the component under test reads
  mockedUseUpdateThread.mockReturnValue({ mutate: vi.fn(), isPending: false } as never)
  vi.mocked(readingBoundariesApi.batch).mockResolvedValue({
    evaluator: 'enabled',
    threads: { 1: { thread_id: 1, state: 'available', summary: 'Available now', blockers: [] } },
  })
  vi.mocked(dependenciesApi.getBatchBlockingInfo).mockResolvedValue({
    threads: { 1: { is_blocked: false, blocking_reasons: [], blocking_dependencies: [] } },
  })
  vi.mocked(dependenciesApi.getConnectedThreads).mockResolvedValue({ thread_id: 1, connected_threads: [] })
  vi.mocked(tagsApi.threadIssuesEffective).mockResolvedValue({ thread_id: 1, issues: [] })
  mockedIssuesApiListCreators.mockResolvedValue({ thread_id: 1, issues: [] })
  vi.spyOn(issueCardsApi, 'fetchCards').mockResolvedValue([])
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

it('keeps the collapsed Issues count aligned with the expanded list when the stored total is stale', async () => {
  // #6587: a suppressed/merged row can leave threads.total_issues at 3 while
  // the actual expanded list has two visible issues. Once the list is loaded,
  // the header must use the same count as the list and keep it after collapse.
  // SAFETY: the stubbed thread supplies only the fields this view reads
  mockedThreadsApiGet.mockResolvedValue({
    id: 1, title: 'X-men unlimited', issues_remaining: 1, queue_position: 1,
    status: 'active', total_issues: 3, next_unread_issue_number: '45', notes: null,
  } as never)
  mockedIssuesApiList.mockResolvedValue({
    issues: [
      { id: 21, thread_id: 1, issue_number: '21', status: 'read', read_at: 'now', created_at: 'now' },
      { id: 45, thread_id: 1, issue_number: '45', status: 'unread', read_at: null, created_at: 'now' },
    ],
    next_page_token: null,
    total_count: 2,
    page_size: 100,
  })
  renderPage()
  await waitFor(() => expect(screen.getByText('X-men unlimited')).toBeInTheDocument())
  expect(screen.getByText('Issues (3)')).toBeInTheDocument()

  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(screen.getByText('#21')).toBeInTheDocument())
  expect(screen.getByText('Issues (2)')).toBeInTheDocument()

  await user.click(screen.getByRole('button', { name: 'Collapse' }))
  expect(screen.getByText('Issues (2)')).toBeInTheDocument()
})
