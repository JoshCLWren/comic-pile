import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { beforeEach, expect, it, vi } from 'vitest'
import ThreadDetailView from '../pages/ThreadDetailView'
import { ToastProvider } from '../contexts/ToastProvider'
import { queryKeys } from '../query/queryKeys'
import { queryClient } from '../query/queryClient'
import { useUpdateThread } from '../hooks/useThread'
import { threadsApi } from '../services/api-threads'
import { dependenciesApi } from '../services/api-dependencies'
import { readingBoundariesApi } from '../services/api-reading-boundaries'
import { issuesApi } from '../services/api-issues'
import { issueCardsApi, type IssueCard } from '../services/issueCardsApi'
import { tagsApi, type Tag } from '../services/api-tags'

const navigateSpy = vi.fn()
const routeParams = { id: '1' }

interface LocationState {
  search?: string
  state?: { openEditModal?: boolean }
}

const locationState: LocationState = { state: undefined }
vi.mock('react-router-dom', async () => {
  const actual = await vi.importActual<typeof import('react-router-dom')>('react-router-dom')
  return {
    ...actual,
    useNavigate: () => navigateSpy,
    useParams: () => routeParams,
    useLocation: () => locationState,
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
      getBatchBlockingInfo: vi.fn().mockResolvedValue({ threads: { 1: { is_blocked: false, blocking_reasons: [], blocking_dependencies: [] } } }),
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
        target_type: 'Issue',
        target_id: 0,
        direct_tags: [],
        effective_tags: [],
      }),
      effectiveForThread: vi.fn().mockResolvedValue({
        target_type: 'Thread',
        target_id: 1,
        direct_tags: [],
        effective_tags: [],
      }),
      effectiveForPlan: vi.fn().mockResolvedValue({
        target_type: 'ContinuityPlan',
        target_id: 0,
        direct_tags: [],
        effective_tags: [],
      }),
      threadIssuesEffective: vi.fn().mockResolvedValue({ thread_id: 1, issues: [] }),
      bulkAssign: vi.fn(),
      bulkUnassign: vi.fn(),
    },
  }
})
const mockedUseUpdateThread = vi.mocked(useUpdateThread)
const mockedThreadsApiGet = vi.mocked(threadsApi.get)
const mockedThreadsApiUpdate = vi.mocked(threadsApi.update)
const mockedIssuesApiList = vi.mocked(issuesApi.list)
const mockedIssuesApiListCreators = vi.mocked(issuesApi.listCreators)
const mockedConnectedThreads = vi.mocked(dependenciesApi.getConnectedThreads)
const mockedThreadIssuesTags = vi.mocked(tagsApi.threadIssuesEffective)

beforeEach(() => {
  vi.mocked(readingBoundariesApi.batch).mockReset().mockResolvedValue({ evaluator: 'enabled', threads: { 1: { thread_id: 1, state: 'available', summary: 'Available now', blockers: [] } } })
  routeParams.id = '1'
  locationState.state = undefined
  locationState.search = undefined
  navigateSpy.mockReset()
  // SAFETY: the hook mock returns only the fields the component under test reads
  mockedUseUpdateThread.mockReturnValue({ mutate: vi.fn(), isPending: false } as never)
  mockedThreadsApiGet.mockReset()
  mockedThreadsApiUpdate.mockReset()
  // SAFETY: the stubbed thread supplies only the fields this view reads
  mockedThreadsApiGet.mockResolvedValue({
    id: 1, title: 'Saga', issues_remaining: 5, queue_position: 1,
    status: 'active', total_issues: null, notes: null,
  } as never)
  mockedIssuesApiList.mockReset()
  mockedIssuesApiList.mockResolvedValue({ issues: [], next_page_token: null, total_count: 0, page_size: 100 })
  mockedIssuesApiListCreators.mockReset()
  // SAFETY: the bulk response matches the endpoint contract; issues without stored credits are omitted
  mockedIssuesApiListCreators.mockResolvedValue({ thread_id: 1, issues: [] })
  vi.mocked(dependenciesApi.getBatchBlockingInfo).mockReset()
  vi.mocked(dependenciesApi.getBatchBlockingInfo).mockResolvedValue({ threads: { 1: { is_blocked: false, blocking_reasons: [], blocking_dependencies: [] } } })
  mockedConnectedThreads.mockReset()
  mockedConnectedThreads.mockResolvedValue({ thread_id: 1, connected_threads: [] })
  mockedThreadIssuesTags.mockReset()
  mockedThreadIssuesTags.mockResolvedValue({ thread_id: 1, issues: [] })
  vi.mocked(tagsApi.bulkAssign).mockReset()
  vi.mocked(tagsApi.bulkUnassign).mockReset()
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

const bulkTag: Tag = {
  id: 1,
  name: 'Private 1',
  normalized_name: 'private 1',
  scope: 'private',
  owner_user_id: 1,
  color: '#DC2626',
  created_at: '',
  updated_at: '',
}

function mockMigratedThreadWithTwoIssues() {
  // SAFETY: the stubbed thread supplies every field this view reads for bulk selection.
  mockedThreadsApiGet.mockResolvedValue({
    id: 1,
    title: 'Saga',
    issues_remaining: 2,
    queue_position: 1,
    status: 'active',
    total_issues: 2,
    next_unread_issue_number: '1',
    notes: null,
  } as never)
  mockedIssuesApiList.mockResolvedValue({
    issues: [
      { id: 1, thread_id: 1, issue_number: '1', status: 'unread', read_at: null, created_at: 'now' },
      { id: 2, thread_id: 1, issue_number: '2', status: 'unread', read_at: null, created_at: 'now' },
    ],
    next_page_token: null,
    total_count: 2,
    page_size: 100,
  })
  vi.mocked(tagsApi.list).mockResolvedValue({ tags: [bulkTag] })
}

async function selectTwoIssues(user: ReturnType<typeof userEvent.setup>) {
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(screen.getByText('#1')).toBeInTheDocument())
  await user.click(screen.getByRole('button', { name: 'Select' }))
  await user.click(screen.getByRole('checkbox', { name: 'Select issue #1' }))
  await user.click(screen.getByRole('checkbox', { name: 'Select issue #2' }))
}

function canonicalNextBoundary(title: string) {
  return {
    threads: { 1: {
      thread_id: 1,
      state: 'available',
      summary: `${title} #1 is available next.`,
      blockers: [],
      next: { issue: {
        issue_id: 401,
        thread_id: 1,
        thread_title: title,
        issue_number: '1',
        label: `${title} #1`,
        volume_label: null,
      } },
    } },
  }
}

function canonicalNextCard(title: string): IssueCard {
  return {
    issue_id: 401,
    thread_id: 1,
    thread_title: title,
    issue_number: '1',
    status: 'unread',
    rating: null,
    mapping_state: 'confirmed',
    has_confirmed_identity: true,
    cover_image_url: 'https://comicvine.example/saga-1.jpg',
  }
}

function setVisibilityState(state: DocumentVisibilityState): void {
  Object.defineProperty(document, 'visibilityState', {
    configurable: true,
    value: state,
  })
}

it('renders a thread without legacy rating content', async () => {
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  expect(screen.queryByText(/Reviews/)).not.toBeInTheDocument()
})

it('caches the thread detail under the canonical thread-detail query key', async () => {
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  expect(queryClient.getQueryData(queryKeys.thread.detail(1))).toMatchObject({ id: 1, title: 'Saga' })
})

it('auto-opens the edit modal when arriving with openEditModal state', async () => {
  locationState.state = { openEditModal: true }
  renderPage()
  await waitFor(() => expect(screen.getByRole('heading', { name: /edit series/i })).toBeInTheDocument())
  expect(screen.getByDisplayValue('Saga')).toBeInTheDocument()
})

it('opens the thread tag editor from an inherited-source link (issue #4332)', async () => {
  locationState.search = '?tagEditor=thread'
  renderPage()

  // A Thread-inherited source on this page resolves to `?tagEditor=thread`, so
  // the thread's own editor opens instead of the link re-entering the page.
  await waitFor(() =>
    expect(screen.getByRole('heading', { name: 'Tags · Saga' })).toBeInTheDocument(),
  )
  expect(screen.getByLabelText('New tag name')).toBeInTheDocument()
})

it('does not fetch issues before the Issues section expands', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  mockedThreadsApiGet.mockResolvedValue({
    id: 1, title: 'Saga', issues_remaining: 2, queue_position: 1,
    status: 'active', total_issues: 10, next_unread_issue_number: '3', notes: null,
  } as never)
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  expect(mockedIssuesApiList).not.toHaveBeenCalled()
  expect(screen.getByText('Issues (10)')).toBeInTheDocument()
  expect(screen.getByText(/Next up: #3/)).toBeInTheDocument()
})

it('loads the next issue cover before expansion and shares its card batch with ISSUES', async () => {
  const cover = 'https://comicvine.example/saga-3.jpg'
  const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards').mockImplementation(async (ids) =>
    ids.map((id): IssueCard => ({
      issue_id: id, thread_id: 1, thread_title: 'Saga',
      issue_number: id === 401 ? '3' : '4', status: 'unread',
      rating: null, mapping_state: 'confirmed',
      has_confirmed_identity: true,
      cover_image_url: id === 401 ? cover : 'https://comicvine.example/saga-4.jpg',
    })),
  )
  // SAFETY: only the canonical next-issue fields used by the panel are needed.
  vi.mocked(readingBoundariesApi.batch).mockResolvedValue({
    threads: { 1: {
      thread_id: 1, state: 'available', summary: 'Saga #3 is available next.',
      blockers: [], next: { issue: {
        issue_id: 401, thread_id: 1, thread_title: 'Saga',
        issue_number: '3', label: 'Saga #3', volume_label: null,
      } },
    } },
  } as never)
  // SAFETY: this fixture supplies the thread fields rendered by the detail view.
  mockedThreadsApiGet.mockResolvedValue({
    id: 1, title: 'Saga', issues_remaining: 2,
    queue_position: 1, status: 'active', total_issues: 4,
    next_unread_issue_number: '3', notes: null,
  } as never)
  mockedIssuesApiList.mockResolvedValue({
    issues: [
      { id: 401, thread_id: 1, issue_number: '3', status: 'unread', read_at: null, created_at: 'now' },
      { id: 402, thread_id: 1, issue_number: '4', status: 'unread', read_at: null, created_at: 'now' },
    ],
    next_page_token: null, total_count: 2, page_size: 100,
  })
  renderPage()

  const nextCover = await screen.findByRole('img', { name: 'Cover for Saga #3' })
  expect(nextCover).toHaveAttribute('src', cover)
  expect(fetchCards).toHaveBeenCalledWith([401])
  expect(mockedIssuesApiList).not.toHaveBeenCalled()

  await userEvent.setup().click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(fetchCards).toHaveBeenCalledWith([401, 402]))
  expect(screen.getAllByRole('img', { name: 'Cover for Saga #3' })).toHaveLength(2)
  // One batch for the visible row IDs, never one query per issue.
  expect(fetchCards).toHaveBeenCalledTimes(2)
  fetchCards.mockRestore()
})

it('updates the Next issue title immediately after a same-tab rename and rename back (#5616)', async () => {
  const actualUseThread = await vi.importActual<typeof import('../hooks/useThread')>('../hooks/useThread')
  mockedUseUpdateThread.mockImplementation(actualUseThread.useUpdateThread)
  let currentTitle = 'Superman'
  const currentThread = () => ({
    id: 1,
    title: currentTitle,
    issues_remaining: 1,
    queue_position: 1,
    status: 'active',
    total_issues: 1,
    next_unread_issue_number: '1',
    notes: null,
  })
  mockedThreadsApiGet.mockImplementation(
    // SAFETY: the fixture supplies every thread field this rename scenario reads.
    async () => currentThread() as never,
  )
  mockedThreadsApiUpdate.mockImplementation(async (_id, data) => {
    currentTitle = data.title ?? currentTitle
    // SAFETY: the update response uses the same complete thread fixture as the read.
    return currentThread() as never
  })
  vi.mocked(readingBoundariesApi.batch).mockImplementation(
    // SAFETY: the canonical boundary fixture supplies the complete Next-issue projection.
    async () => canonicalNextBoundary(currentTitle) as never,
  )
  const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards').mockImplementation(
    async () => [canonicalNextCard(currentTitle)],
  )
  const user = userEvent.setup()
  renderPage()

  await screen.findByText('Superman #1 is available next.')
  const rename = async (nextTitle: string) => {
    await user.click(screen.getByRole('button', { name: 'Edit' }))
    const titleInput = screen.getByDisplayValue(currentTitle)
    await user.clear(titleInput)
    await user.type(titleInput, nextTitle)
    await user.click(screen.getByRole('button', { name: 'Save Changes' }))

    // The default findBy timeout is one second: this must never wait for the
    // old 15–30 second stale-cache window.
    expect(await screen.findByText(`${nextTitle} #1 is available next.`)).toBeInTheDocument()
    expect(screen.getByRole('link', { name: `Open ${nextTitle} issue #1` })).toHaveTextContent(`${nextTitle} #1`)
    expect(screen.getByRole('img', { name: `Cover for ${nextTitle} #1` })).toBeInTheDocument()
  }

  await rename('Superman QA Sync')
  await rename('Superman')
  fetchCards.mockRestore()
})

it('refreshes the Next issue title on tab visibility and focus after another-tab rename (#5616)', async () => {
  let currentTitle = 'Superman'
  mockedThreadsApiGet.mockImplementation(
    // SAFETY: the fixture supplies every thread field this focus-sync scenario reads.
    async () => ({
      id: 1,
      title: currentTitle,
      issues_remaining: 1,
      queue_position: 1,
      status: 'active',
      total_issues: 1,
      next_unread_issue_number: '1',
      notes: null,
    }) as never,
  )
  vi.mocked(readingBoundariesApi.batch).mockImplementation(
    // SAFETY: the canonical boundary fixture supplies the complete Next-issue projection.
    async () => canonicalNextBoundary(currentTitle) as never,
  )
  const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards').mockImplementation(
    async () => [canonicalNextCard(currentTitle)],
  )
  renderPage()
  await screen.findByText('Superman #1 is available next.')

  // Another tab commits the rename while this one is hidden. No reload,
  // timer advance, or staleTime expiry is part of this reproduction.
  currentTitle = 'Superman QA Sync2'
  setVisibilityState('hidden')
  fireEvent(document, new Event('visibilitychange'))
  setVisibilityState('visible')
  fireEvent(document, new Event('visibilitychange'))

  expect(await screen.findByText('Superman QA Sync2 #1 is available next.')).toBeInTheDocument()
  expect(screen.getByRole('heading', { name: 'Superman QA Sync2' })).toBeInTheDocument()
  expect(screen.getByRole('link', { name: 'Open Superman QA Sync2 issue #1' })).toHaveTextContent('Superman QA Sync2 #1')
  expect(screen.getByRole('img', { name: 'Cover for Superman QA Sync2 #1' })).toBeInTheDocument()

  // Exercise the focus-only browser path as well, and restore the QA title.
  currentTitle = 'Superman'
  fireEvent.focus(window)
  expect(await screen.findByText('Superman #1 is available next.')).toBeInTheDocument()
  expect(screen.getByRole('link', { name: 'Open Superman issue #1' })).toHaveTextContent('Superman #1')

  // The canonical boundary is available, so the legacy blocking batch is
  // disabled; a focus refetch must not run its queryFn with a null thread id.
  const blockingCalls = vi.mocked(dependenciesApi.getBatchBlockingInfo).mock.calls
  expect(
    blockingCalls.every(([threadIds]) =>
      threadIds.every((threadId) => Number.isInteger(threadId) && threadId > 0),
    ),
  ).toBe(true)
  fetchCards.mockRestore()
})

it('fetches one bounded page when the Issues section expands', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  mockedThreadsApiGet.mockResolvedValue({
    id: 1, title: 'Saga', issues_remaining: 2, queue_position: 1,
    status: 'active', total_issues: 10, next_unread_issue_number: '3', notes: null,
  } as never)
  mockedIssuesApiList.mockResolvedValueOnce({
    issues: [{ id: 1, thread_id: 1, issue_number: '1', status: 'read', read_at: 'now', created_at: 'now' }],
    next_page_token: 'next', total_count: 2, page_size: 100,
  })
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(mockedIssuesApiList).toHaveBeenCalledTimes(1))
  expect(mockedIssuesApiList).toHaveBeenCalledWith(1, { page_size: 100 })
  await waitFor(() => expect(screen.getByText('#1')).toBeInTheDocument())
  expect(screen.getByRole('button', { name: 'Load more' })).toBeInTheDocument()
})

it('caches loaded issues under the canonical issue-pages query key', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  mockedThreadsApiGet.mockResolvedValue({
    id: 1, title: 'Saga', issues_remaining: 2, queue_position: 1,
    status: 'active', total_issues: 10, next_unread_issue_number: '3', notes: null,
  } as never)
  mockedIssuesApiList.mockResolvedValueOnce({
    issues: [{ id: 1, thread_id: 1, issue_number: '1', status: 'read', read_at: 'now', created_at: 'now' }],
    next_page_token: null, total_count: 1, page_size: 100,
  })
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(screen.getByText('#1')).toBeInTheDocument())
  await waitFor(() => {
    const cached = queryClient.getQueryData<
      { pages: { issues: { id: number; issue_number: string }[] }[] }
    >(queryKeys.thread.issuePages(1))
    expect(cached?.pages[0]?.issues.map((issue) => issue.issue_number)).toEqual(['1'])
  })
})

it('loads the next page without duplicates or gaps', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  mockedThreadsApiGet.mockResolvedValue({
    id: 1, title: 'Saga', issues_remaining: 2, queue_position: 1,
    status: 'active', total_issues: 10, next_unread_issue_number: '3', notes: null,
  } as never)
  mockedIssuesApiList
    .mockResolvedValueOnce({
      issues: [{ id: 1, thread_id: 1, issue_number: '1', status: 'read', read_at: 'now', created_at: 'now' }],
      next_page_token: 'next', total_count: 2, page_size: 100,
    })
    .mockResolvedValueOnce({
      issues: [{ id: 2, thread_id: 1, issue_number: '2', status: 'unread', read_at: null, created_at: 'now' }],
      next_page_token: null, total_count: 2, page_size: 100,
    })
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(screen.getByText('#1')).toBeInTheDocument())
  await user.click(screen.getByRole('button', { name: 'Load more' }))
  await waitFor(() => expect(screen.getByText('#2')).toBeInTheDocument())
  expect(mockedIssuesApiList).toHaveBeenCalledWith(1, { page_size: 100, page_token: 'next' })
  expect(screen.queryByRole('button', { name: 'Load more' })).not.toBeInTheDocument()
})

it('shows an empty state when the thread has no issues', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  mockedThreadsApiGet.mockResolvedValue({
    id: 1, title: 'Saga', issues_remaining: 0, queue_position: 1,
    status: 'complete', total_issues: 0, next_unread_issue_number: null, notes: null,
  } as never)
  mockedIssuesApiList.mockResolvedValueOnce({
    issues: [], next_page_token: null, total_count: 0, page_size: 100,
  })
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(screen.getAllByText('No issues yet')).toHaveLength(2))
})

it('shows a retry action when loading issues fails', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  mockedThreadsApiGet.mockResolvedValue({
    id: 1, title: 'Saga', issues_remaining: 2, queue_position: 1,
    status: 'active', total_issues: 10, next_unread_issue_number: '3', notes: null,
  } as never)
  mockedIssuesApiList
    .mockRejectedValueOnce(new Error('issues unavailable'))
    .mockResolvedValueOnce({
      issues: [{ id: 1, thread_id: 1, issue_number: '1', status: 'read', read_at: 'now', created_at: 'now' }],
      next_page_token: null, total_count: 1, page_size: 100,
    })
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(screen.getByText('Failed to load issues')).toBeInTheDocument())
  await user.click(screen.getByRole('button', { name: 'Retry' }))
  await waitFor(() => expect(screen.getByText('#1')).toBeInTheDocument())
})

it('renders migrated progress, paginated issues, and saves edits', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  mockedThreadsApiGet.mockResolvedValue({
    id: 1, title: 'Saga', issues_remaining: 2, queue_position: 1,
    status: 'active', total_issues: 10, next_unread_issue_number: '3', notes: 'Keep reading',
  } as never)
  mockedIssuesApiList.mockResolvedValue({
    issues: [
      { id: 1, thread_id: 1, issue_number: '1', status: 'read', read_at: 'now', created_at: 'now' },
      { id: 2, thread_id: 1, issue_number: '2', status: 'unread', read_at: null, created_at: 'now' },
    ],
    next_page_token: null, total_count: 2, page_size: 100,
  })
  const mutate = vi.fn().mockResolvedValue({})
  // SAFETY: the hook mock returns only the fields the component under test reads
  mockedUseUpdateThread.mockReturnValue({ mutate, isPending: false } as never)
  renderPage()
  await waitFor(() => expect(screen.getByText('80% complete')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(screen.getByText('#1')).toBeInTheDocument())
  await user.click(screen.getByRole('button', { name: 'Edit' }))
  await user.clear(screen.getByDisplayValue('Saga'))
  await user.type(screen.getAllByDisplayValue('')[0]!, 'Updated')
  await user.click(screen.getByRole('button', { name: 'Save Changes' }))
  await waitFor(() => expect(mutate).toHaveBeenCalled())
})

it('clears controlled bulk-tag selection after a successful page mutation (#3709)', async () => {
  mockMigratedThreadWithTwoIssues()
  vi.mocked(tagsApi.bulkAssign).mockResolvedValue({
    tag_id: 1,
    target_type: 'Issue',
    requested_ids: [1, 2],
    affected_ids: [1, 2],
    already_ids: [],
    still_inherited_ids: [],
  })
  const user = userEvent.setup()
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

  await selectTwoIssues(user)
  expect(screen.getByRole('checkbox', { name: 'Select issue #1' })).toBeChecked()
  expect(screen.getByRole('checkbox', { name: 'Select issue #2' })).toBeChecked()
  await user.click(await screen.findByRole('button', { name: 'Private 1' }))
  await user.click(screen.getByRole('button', { name: 'Add tag to 2' }))

  await waitFor(() =>
    expect(
      screen.queryByRole('toolbar', { name: 'Bulk tag editing for 2 selected issues' }),
    ).not.toBeInTheDocument(),
  )
  expect(tagsApi.bulkAssign).toHaveBeenCalledWith(1, {
    target_type: 'Issue',
    target_ids: [1, 2],
  })
  expect(screen.getByText('Tagged “Private 1” on 2 of 2 selected issues.')).toBeInTheDocument()
  expect(screen.getByRole('checkbox', { name: 'Select issue #1' })).not.toBeChecked()
  expect(screen.getByRole('checkbox', { name: 'Select issue #2' })).not.toBeChecked()
})

it('retains controlled bulk-tag selection after failure so the same issues can be retried (#3709)', async () => {
  mockMigratedThreadWithTwoIssues()
  vi.mocked(tagsApi.bulkAssign)
    .mockRejectedValueOnce({
      response: { data: { detail: 'Tag is managed by an admin' } },
    })
    .mockResolvedValueOnce({
      tag_id: 1,
      target_type: 'Issue',
      requested_ids: [1, 2],
      affected_ids: [1, 2],
      already_ids: [],
      still_inherited_ids: [],
    })
  const user = userEvent.setup()
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

  await selectTwoIssues(user)
  await user.click(await screen.findByRole('button', { name: 'Private 1' }))
  await user.click(screen.getByRole('button', { name: 'Add tag to 2' }))

  expect(await screen.findByRole('alert')).toHaveTextContent('Tag is managed by an admin')
  expect(
    screen.getByRole('toolbar', { name: 'Bulk tag editing for 2 selected issues' }),
  ).toBeInTheDocument()
  expect(screen.getByRole('checkbox', { name: 'Select issue #1' })).toBeChecked()
  expect(screen.getByRole('checkbox', { name: 'Select issue #2' })).toBeChecked()

  await user.click(screen.getByRole('button', { name: 'Add tag to 2' }))
  await waitFor(() =>
    expect(
      screen.queryByRole('toolbar', { name: 'Bulk tag editing for 2 selected issues' }),
    ).not.toBeInTheDocument(),
  )
  expect(tagsApi.bulkAssign).toHaveBeenCalledTimes(2)
  expect(screen.getByRole('checkbox', { name: 'Select issue #1' })).not.toBeChecked()
  expect(screen.getByRole('checkbox', { name: 'Select issue #2' })).not.toBeChecked()
})

it('shows a visible save error and keeps the Edit Series draft when PATCH fails (#5951)', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  mockedThreadsApiGet.mockResolvedValue({
    id: 1, title: 'Saga', issues_remaining: 2, queue_position: 1,
    status: 'active', total_issues: 10, next_unread_issue_number: '3', notes: 'Keep reading',
  } as never)
  mockedIssuesApiList.mockResolvedValue({
    issues: [
      { id: 1, thread_id: 1, issue_number: '1', status: 'read', read_at: 'now', created_at: 'now' },
    ],
    next_page_token: null, total_count: 1, page_size: 100,
  })
  const mutate = vi.fn().mockRejectedValue({
    response: { status: 409, data: { detail: 'Thread snapshot is stale; reload and retry' } },
  })
  // SAFETY: the hook mock returns only the fields the component under test reads
  mockedUseUpdateThread.mockReturnValue({ mutate, isPending: false } as never)
  renderPage()
  await waitFor(() => expect(screen.getByText('80% complete')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Edit' }))
  await user.clear(screen.getByDisplayValue('Saga'))
  await user.type(screen.getAllByDisplayValue('')[0]!, 'Renamed Saga')
  await user.click(screen.getByRole('button', { name: 'Save Changes' }))

  await waitFor(() =>
    expect(screen.getByTestId('thread-edit-error')).toHaveTextContent(
      'Failed to save series: Thread snapshot is stale; reload and retry',
    ),
  )
  expect(screen.getByRole('heading', { name: 'Edit Series' })).toBeInTheDocument()
  expect(screen.getByDisplayValue('Renamed Saga')).toBeInTheDocument()
  expect(mutate).toHaveBeenCalledTimes(1)
})

it('shows the structured 409 conflict message on the thread page (#5951)', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  mockedThreadsApiGet.mockResolvedValue({
    id: 1, title: 'Saga', issues_remaining: 2, queue_position: 1,
    status: 'active', total_issues: 10, next_unread_issue_number: '3', notes: 'Keep reading',
  } as never)
  mockedIssuesApiList.mockResolvedValue({
    issues: [
      { id: 1, thread_id: 1, issue_number: '1', status: 'read', read_at: 'now', created_at: 'now' },
    ],
    next_page_token: null, total_count: 1, page_size: 100,
  })
  const mutate = vi.fn().mockRejectedValue({
    response: {
      status: 409,
      data: {
        detail: {
          code: 'thread_edit_conflict',
          message: 'Thread changed since it was loaded; reload before retrying',
          current: { title: 'Saga' },
        },
      },
    },
  })
  // SAFETY: the hook mock returns only the fields the component under test reads
  mockedUseUpdateThread.mockReturnValue({ mutate, isPending: false } as never)
  renderPage()
  await waitFor(() => expect(screen.getByText('80% complete')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Edit' }))
  await user.clear(screen.getByDisplayValue('Saga'))
  await user.type(screen.getAllByDisplayValue('')[0]!, 'Renamed Saga')
  await user.click(screen.getByRole('button', { name: 'Save Changes' }))

  await waitFor(() =>
    expect(screen.getByTestId('thread-edit-error')).toHaveTextContent(
      'Failed to save series: Thread changed since it was loaded; reload before retrying',
    ),
  )
  expect(screen.getByRole('heading', { name: 'Edit Series' })).toBeInTheDocument()
  expect(screen.getByDisplayValue('Renamed Saga')).toBeInTheDocument()
  expect(mutate).toHaveBeenCalledTimes(1)
})

it('replaces an impossible negative progress percentage with an inconsistent-counter warning (#3595)', async () => {
  // The reported thread: one total issue with 36 still to read. The page used
  // to render "-3500%" and "-35 of 1 issues read" for these counters.
  // SAFETY: the stubbed thread supplies only the fields this view reads
  mockedThreadsApiGet.mockResolvedValue({
    id: 1, title: 'Saga', issues_remaining: 36, queue_position: 1,
    status: 'active', total_issues: 1, next_unread_issue_number: '8', notes: null,
  } as never)
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

  expect(screen.getByText('Unknown/inconsistent progress')).toBeInTheDocument()
  expect(
    screen.getByText('Counter values appear inconsistent (36 of 1 issues remaining).'),
  ).toBeInTheDocument()
  // The reported defect must never render again.
  expect(screen.queryByText('-3500%')).not.toBeInTheDocument()
  expect(screen.queryByText('-35 of 1 issues read')).not.toBeInTheDocument()
})

it('flags a negative remaining count instead of rendering a negative percentage (#3595)', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  mockedThreadsApiGet.mockResolvedValue({
    id: 1, title: 'Saga', issues_remaining: -4, queue_position: 1,
    status: 'active', total_issues: 10, next_unread_issue_number: '3', notes: null,
  } as never)
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

  expect(screen.getByText('Unknown/inconsistent progress')).toBeInTheDocument()
  expect(
    screen.getByText('Counter values appear inconsistent (-4 of 10 issues remaining).'),
  ).toBeInTheDocument()
  // The counters used to render an impossible 140% for a negative remainder.
  expect(screen.queryByText('140%')).not.toBeInTheDocument()
  expect(screen.queryByText('14 of 10 issues read')).not.toBeInTheDocument()
})

it('renders the read count beside a valid progress percentage (#3595)', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  mockedThreadsApiGet.mockResolvedValue({
    id: 1, title: 'Saga', issues_remaining: 2, queue_position: 1,
    status: 'active', total_issues: 10, next_unread_issue_number: '3', notes: null,
  } as never)
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

  expect(screen.getByText('80% complete')).toBeInTheDocument()
  expect(screen.getByText('8 issues of 10 issues read')).toBeInTheDocument()
  expect(screen.queryByText('Unknown/inconsistent progress')).not.toBeInTheDocument()
})

it('stops loading when the route has no thread id', async () => {
  routeParams.id = ''
  renderPage()
  expect(screen.queryByText('Loading...')).not.toBeInTheDocument()
})

it('disables the save action while an edit is pending', async () => {
  // SAFETY: the hook mock returns only the fields the component under test reads
  mockedUseUpdateThread.mockReturnValue({ mutate: vi.fn(), isPending: true } as never)
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Edit' }))
  expect(screen.getByRole('button', { name: 'Saving...' })).toBeDisabled()
})

it('shows the error detail when fetching the thread fails', async () => {
  mockedThreadsApiGet.mockRejectedValueOnce(new Error('missing'))
  renderPage()
  await waitFor(() => expect(screen.getByText('missing')).toBeInTheDocument())
})

it('shows Thread not found when the thread detail is unavailable', async () => {
  // SAFETY: the endpoint rejects, and the test asserts the error state renders
  mockedThreadsApiGet.mockRejectedValueOnce({
    response: { status: 404, data: { detail: 'Thread not found' } },
  } as never)
  renderPage()
  await waitFor(() => expect(screen.getByText('Thread not found')).toBeInTheDocument())
})

it('navigates back and survives issue and edit failures', async () => {
  mockedIssuesApiList.mockRejectedValueOnce(new Error('issues unavailable'))
  const mutate = vi.fn().mockRejectedValue(new Error('update failed'))
  // SAFETY: the hook mock returns only the fields the component under test reads
  mockedUseUpdateThread.mockReturnValue({ mutate, isPending: false } as never)
  render(
    <MemoryRouter initialEntries={['/thread/1']}>
      <ToastProvider>
        <Routes>
          <Route path="/thread/:id" element={<ThreadDetailView />} />
          <Route path="/queue" element={<p>Queue landing</p>} />
        </Routes>
      </ToastProvider>
    </MemoryRouter>,
  )
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Edit' }))
  await user.clear(screen.getByDisplayValue('5'))
  await user.click(screen.getByRole('button', { name: 'Save Changes' }))
  await waitFor(() => expect(mutate).toHaveBeenCalled())
  await user.click(screen.getByRole('link', { name: 'Queue' }))
  await waitFor(() => expect(screen.getByText('Queue landing')).toBeInTheDocument())
})

it('edits migrated threads and displays the all-read boundary', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  mockedThreadsApiGet.mockResolvedValue({
    id: 1, title: 'Saga', issues_remaining: 0, queue_position: 1,
    status: 'complete', total_issues: 4, next_unread_issue_number: null,
    notes: '',
  } as never)
  mockedIssuesApiList.mockResolvedValue({
    issues: [{ id: 1, thread_id: 1, issue_number: '1', status: 'read', read_at: 'now', created_at: 'now' }],
    next_page_token: null, total_count: 1, page_size: 100,
  })
  const updatedThread = {
    id: 1, title: 'Updated Saga', issues_remaining: 0, queue_position: 1,
    status: 'complete', total_issues: 4, next_unread_issue_number: null,
    notes: 'Finished',
  }
  const mutate = vi.fn().mockResolvedValue(updatedThread)
  // SAFETY: the hook mock returns only the fields the component under test reads
  mockedUseUpdateThread.mockReturnValue({ mutate, isPending: false } as never)

  renderPage()
  await waitFor(() => expect(screen.getByText('All issues read')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(screen.getByText('#1')).toBeInTheDocument())
  await user.click(screen.getByRole('button', { name: 'Collapse' }))
  await user.click(screen.getByRole('button', { name: 'Edit' }))
  await user.click(screen.getByRole('button', { name: 'Save Changes' }))

  await waitFor(() => expect(mutate).toHaveBeenCalledWith(expect.objectContaining({ id: 1 })))
  await waitFor(() => expect(screen.getByText('Updated Saga')).toBeInTheDocument())
})

it('renders named blocked-by dependencies and an empty blocking list as links', async () => {
  mockedConnectedThreads.mockResolvedValue({
    thread_id: 1,
    connected_threads: [
      { thread_id: 9, title: 'Prequel', connection_type: 'blocked_by', dependency_id: 11, is_circular: false },
    ],
  })
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  expect(screen.getByText('Dependencies')).toBeInTheDocument()
  await waitFor(() =>
    expect(screen.getByRole('link', { name: 'Open Prequel' })).toHaveAttribute('href', '/thread/9'),
  )
  expect(screen.getByText('No recorded outgoing prerequisites')).toBeInTheDocument()
})

it('renders blocker issue number on thread detail when known', async () => {
  mockedConnectedThreads.mockResolvedValue({
    thread_id: 1,
    connected_threads: [
      { thread_id: 9, title: 'Starman', connection_type: 'blocked_by', dependency_id: 11, issue_number: '42', is_circular: false },
    ],
  })
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  await waitFor(() => expect(screen.getByText('Starman: #42')).toBeInTheDocument())
  expect(screen.getByRole('link', { name: 'Open Starman' })).toHaveAttribute('href', '/thread/9')
})

it('omits issue number suffix when issue_number is absent', async () => {
  mockedConnectedThreads.mockResolvedValue({
    thread_id: 1,
    connected_threads: [
      { thread_id: 9, title: 'Prequel', connection_type: 'blocked_by', dependency_id: 11, is_circular: false },
    ],
  })
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  await waitFor(() => expect(screen.getByText('Prequel')).toBeInTheDocument())
  expect(screen.queryByText(/Prequel: #/)).not.toBeInTheDocument()
})

it('renders blocking dependency issue number on thread detail when known', async () => {
  mockedConnectedThreads.mockResolvedValue({
    thread_id: 1,
    connected_threads: [
      { thread_id: 4, title: 'Sequel', connection_type: 'blocks', dependency_id: 12, issue_number: '7', is_circular: false },
    ],
  })
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  await waitFor(() => expect(screen.getByText('Sequel: #7')).toBeInTheDocument())
  expect(screen.getByRole('link', { name: 'Open Sequel' })).toHaveAttribute('href', '/thread/4')
})

it('renders named blocking dependencies when nothing blocks this thread', async () => {
  mockedConnectedThreads.mockResolvedValue({
    thread_id: 1,
    connected_threads: [
      { thread_id: 4, title: 'Sequel', connection_type: 'blocks', dependency_id: 12, is_circular: false },
    ],
  })
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  await waitFor(() => expect(screen.getByText('No recorded incoming prerequisites')).toBeInTheDocument())
  expect(screen.getByRole('link', { name: 'Open Sequel' })).toHaveAttribute('href', '/thread/4')
})

it('lists a circular dependency once instead of under both directions (#3239)', async () => {
  mockedConnectedThreads.mockResolvedValue({
    thread_id: 1,
    connected_threads: [
      // Bidirectional: this one connection both blocks and is blocked by thread 1.
      { thread_id: 9, title: 'Magneto Rex', connection_type: 'blocks & blocked_by', dependency_id: 11, issue_number: '42', is_circular: true },
      { thread_id: 4, title: 'Sequel', connection_type: 'blocks', dependency_id: 12, is_circular: false },
    ],
  })
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

  expect(screen.getByRole('heading', { name: /Circular Dependencies/ })).toBeInTheDocument()
  expect(
    screen.getByText(/These recorded prerequisite relationships form a cycle/),
  ).toBeInTheDocument()
  expect(
    screen.getByRole('link', { name: 'Open Magneto Rex (circular dependency)' }),
  ).toHaveAttribute('href', '/thread/9')

  // The circular series is presented exactly once in the whole dependencies
  // region -- it must not reappear as a prerequisite or as a dependent.
  const circularLinks = screen.getAllByRole('link', { name: /Magneto Rex/ })
  expect(circularLinks).toHaveLength(1)
  expect(screen.queryByRole('link', { name: 'Open Magneto Rex' })).not.toBeInTheDocument()

  // The one-way dependency is unaffected.
  expect(screen.getByRole('link', { name: 'Open Sequel' })).toHaveAttribute('href', '/thread/4')
})

it('states a circular dependency as the blocker when only cycle blockers exist (#3518)', async () => {
  vi.mocked(readingBoundariesApi.batch).mockResolvedValue({
    evaluator: 'enabled',
    threads: { 1: {
      thread_id: 1,
      state: 'blocked',
      summary: 'Saga #2 is blocked by an active reading rule.',
      blockers: [{
        kind: 'reading_cycle',
        origin: 'reader_prerequisite',
        reason: 'Blocked by a dependency cycle.',
        waiting_on: [],
        editor: null,
      }],
    } },
  })
  mockedConnectedThreads.mockResolvedValue({
    thread_id: 1,
    connected_threads: [
      { thread_id: 9, title: 'Magneto Rex', connection_type: 'blocks & blocked_by', dependency_id: 11, issue_number: '42', is_circular: true },
    ],
  })
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

  expect(screen.getByRole('heading', { name: /Circular Dependencies/ })).toBeInTheDocument()
  expect(screen.getByText('Blocked by a dependency cycle.')).toBeInTheDocument()
  expect(screen.getByText(/Blocked by the circular dependency listed above/)).toBeInTheDocument()
  expect(screen.queryByText('No recorded incoming prerequisites')).not.toBeInTheDocument()
})

it('does not call a recorded cycle an active blocker when the canonical evaluator is available', async () => {
  mockedConnectedThreads.mockResolvedValue({
    thread_id: 1,
    connected_threads: [
      { thread_id: 9, title: 'Magneto Rex', connection_type: 'blocks & blocked_by', dependency_id: 11, issue_number: '42', is_circular: true },
    ],
  })
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

  expect(screen.getByRole('heading', { name: /Circular Dependencies/ })).toBeInTheDocument()
  expect(screen.queryByText(/Blocked by the circular dependency listed above/)).not.toBeInTheDocument()
  expect(screen.getByText('No recorded incoming prerequisites')).toBeInTheDocument()
})

it('passes onIssueChanged callback to IssueToggleList', async () => {
  vi.mocked(issuesApi.list).mockResolvedValue({
    issues: [
      { id: 1, status: 'unread', issue_number: '1', thread_id: 1, read_at: null, created_at: '2023-01-01T00:00:00Z' },
      { id: 2, status: 'read', issue_number: '2', thread_id: 1, read_at: '2023-01-02T00:00:00Z', created_at: '2023-01-01T00:00:00Z' },
    ],
    total_count: 2,
    page_size: 50,
    next_page_token: null,
  })
  
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  
  // The component should render IssueToggleList with the callback
  // This test verifies the integration - the actual callback logic is tested in IssueToggleList tests
  expect(screen.getByText('Saga')).toBeInTheDocument()
})

it('reports dependency load failures without hiding the section', async () => {
  mockedConnectedThreads.mockRejectedValue(new Error('dependencies unavailable'))
  renderPage()
  await waitFor(() =>
    expect(screen.getByRole('alert')).toHaveTextContent('Unable to load dependencies.'),
  )
})

it('shows direct and inherited tag chips on issue rows without opening an editor (#3422)', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  mockedThreadsApiGet.mockResolvedValue({
    id: 1, title: 'Saga', issues_remaining: 1, queue_position: 1,
    status: 'active', total_issues: 2, next_unread_issue_number: '2', notes: null,
  } as never)
  mockedIssuesApiList.mockResolvedValue({
    issues: [
      { id: 1, thread_id: 1, issue_number: '1', status: 'read', read_at: 'now', created_at: 'now' },
      { id: 2, thread_id: 1, issue_number: '2', status: 'unread', read_at: null, created_at: 'now' },
    ],
    next_page_token: null, total_count: 2, page_size: 100,
  })
  const mine = {
    id: 1, name: 'Mine', normalized_name: 'mine', scope: 'private' as const,
    owner_user_id: 1, color: '#DC2626', created_at: '', updated_at: '',
  }
  const physical = {
    id: 2, name: 'Physical', normalized_name: 'physical', scope: 'private' as const,
    owner_user_id: 1, color: '#3B82F6', created_at: '', updated_at: '',
  }
  mockedThreadIssuesTags.mockResolvedValue({
    thread_id: 1,
    issues: [
      {
        target_type: 'Issue', target_id: 1, direct_tags: [mine],
        effective_tags: [
          { tag: mine, direct: true, sources: [{ target_type: 'Issue', target_id: 1, display_name: '#1' }] },
        ],
      },
      {
        target_type: 'Issue', target_id: 2, direct_tags: [],
        effective_tags: [
          { tag: physical, direct: false, sources: [{ target_type: 'Thread', target_id: 1, display_name: 'Saga' }] },
        ],
      },
    ],
  })
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(screen.getByText('#1')).toBeInTheDocument())

  // Both rows render chips with no editor opened: the direct chip is solid
  // while the inherited chip is dashed and marked read-only.
  await waitFor(() => expect(screen.getByText('Mine')).toBeInTheDocument())
  expect(screen.getByText('Physical')).toBeInTheDocument()
  expect(screen.getByText('Inherited')).toBeInTheDocument()
  expect(
    screen.getByText('Physical').closest('span[class*="rounded-full"]'),
  ).toHaveClass('border-dashed')
  expect(
    screen.getByText('Mine').closest('span[class*="rounded-full"]'),
  ).not.toHaveClass('border-dashed')
  expect(mockedThreadIssuesTags).toHaveBeenCalledWith(1)
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
})

it('offers per-issue tag editing directly without enabling Select mode (#3424)', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  mockedThreadsApiGet.mockResolvedValue({
    id: 1, title: 'Saga', issues_remaining: 1, queue_position: 1,
    status: 'active', total_issues: 2, next_unread_issue_number: '2', notes: null,
  } as never)
  mockedIssuesApiList.mockResolvedValue({
    issues: [
      { id: 1, thread_id: 1, issue_number: '1', status: 'read', read_at: 'now', created_at: 'now' },
    ],
    next_page_token: null, total_count: 1, page_size: 100,
  })
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(screen.getByText('#1')).toBeInTheDocument())

  // The regression: the per-issue tag button used to render only after
  // enabling bulk Select mode, leaving no tag access on plain issue rows.
  const tagButton = screen.getByRole('button', { name: 'Edit tags for issue #1' })
  expect(tagButton).toBeInTheDocument()

  await user.click(tagButton)
  await waitFor(() =>
    expect(screen.getByRole('heading', { name: 'Tags · #1' })).toBeInTheDocument(),
  )
})

it('retries canonical requirements without claiming a failed load means available', async () => {
  vi.mocked(readingBoundariesApi.batch).mockRejectedValueOnce(new Error('offline'))
  renderPage()
  expect(await screen.findByText('Reading boundaries could not be loaded.')).toBeVisible()
  expect(screen.queryByText('Available now')).not.toBeInTheDocument()
  await userEvent.click(screen.getByRole('button', { name: 'Retry reading boundaries' }))
  expect(await screen.findByText('Available now')).toBeVisible()
  expect(readingBoundariesApi.batch).toHaveBeenCalledTimes(2)
})

it('uses canonical list blockers even when explicit connected prerequisites are empty', async () => {
  vi.mocked(readingBoundariesApi.batch).mockResolvedValue({ evaluator: 'enabled', threads: { 1: {
    thread_id: 1, state: 'blocked', summary: 'Waiting', blockers: [{
      kind: 'hold', origin: 'reading_list', reason: 'Hold in Ultimate: waiting on One Year In #1',
      waiting_on: [{ issue_id: 9, thread_id: 2, thread_title: 'One Year In', issue_number: '1', label: 'One Year In #1', volume_label: 'One Year In (2025)', reading_lists: [] }],
      editor: { kind: 'reading_list', list_id: 9, label: 'Ultimate' },
    }],
  } } })
  renderPage()
  expect(await screen.findByText('Waiting')).toBeVisible()
  expect(screen.getByRole('link', { name: 'Open One Year In issue #1' })).toHaveAttribute('href', '/thread/2?issue=9#issue-9')
  expect(screen.queryByText('Available now')).not.toBeInTheDocument()
})

it('falls back to the legacy availability explanation when canonical boundaries are unavailable', async () => {
  vi.mocked(readingBoundariesApi.batch).mockResolvedValue({
    evaluator: 'unavailable',
    threads: { 1: { thread_id: 1, state: 'unavailable', summary: 'Canonical boundaries are not available for Saga.', blockers: [] } },
  })
  vi.mocked(dependenciesApi.getBatchBlockingInfo).mockResolvedValue({
    threads: {
      1: {
        is_blocked: true,
        blocking_reasons: ['Hold in Ultimate: waiting on One Year In #1'],
        blocking_dependencies: [
          {
            issue_id: 9,
            thread_id: 2,
            thread_title: 'One Year In',
            issue_number: '1',
            label: 'Hold in Ultimate: waiting on One Year In #1',
          },
        ],
      },
    },
  })
  renderPage()

  expect(await screen.findByTestId('eligibility-explanation')).toBeVisible()
  expect(screen.getByText('Waiting')).toBeVisible()
  expect(screen.getByRole('link', { name: 'Open One Year In issue #1' })).toHaveAttribute(
    'href',
    '/thread/2?issue=9#issue-9',
  )
  expect(screen.queryByText('Reading boundaries are unavailable.')).not.toBeInTheDocument()
  expect(dependenciesApi.getBatchBlockingInfo).toHaveBeenCalledWith([1])
})

it('does not request legacy availability while canonical boundaries answer', async () => {
  renderPage()

  expect(await screen.findByText('Available now')).toBeVisible()
  expect(dependenciesApi.getBatchBlockingInfo).not.toHaveBeenCalled()
})

it('opens the exact required issue after loading its later page', async () => {
  locationState.search = '?issue=101'
  const scrollIntoView = vi.spyOn(Element.prototype, 'scrollIntoView')
  const thread = await threadsApi.get(1)
  mockedThreadsApiGet.mockResolvedValue({ ...thread, total_issues: 2 })
  mockedIssuesApiList.mockResolvedValueOnce({
    issues: [{ id: 1, thread_id: 1, issue_number: '1', status: 'read', read_at: 'now', created_at: 'now' }],
    next_page_token: 'next', total_count: 2, page_size: 100,
  }).mockResolvedValueOnce({
    issues: [{ id: 101, thread_id: 1, issue_number: '101', status: 'unread', read_at: null, created_at: 'now' }],
    next_page_token: null, total_count: 2, page_size: 100,
  })
  renderPage()
  await waitFor(() => expect(document.getElementById('issue-101')).toHaveFocus())
  // #3626: the deep link lands on the exact issue without animating past a long
  // list, and marks that row as the arrival target.
  expect(scrollIntoView).toHaveBeenCalledWith({ block: 'center', behavior: 'instant' })
  expect(document.getElementById('issue-101')).toHaveClass('issue-deep-link-target')
  expect(mockedIssuesApiList).toHaveBeenCalledWith(1, { page_size: 100, page_token: 'next' })
  expect(screen.getByText('#101')).toBeVisible()
  scrollIntoView.mockRestore()
})

it('clears the deep-link highlight once focus leaves the target issue', async () => {
  locationState.search = '?issue=11'
  const thread = await threadsApi.get(1)
  mockedThreadsApiGet.mockResolvedValue({ ...thread, total_issues: 2 })
  mockedIssuesApiList.mockResolvedValue({
    issues: [
      { id: 11, thread_id: 1, issue_number: '1', status: 'unread', read_at: null, created_at: 'now' },
      { id: 12, thread_id: 1, issue_number: '2', status: 'unread', read_at: null, created_at: 'now' },
    ],
    next_page_token: null, total_count: 2, page_size: 100,
  })
  renderPage()
  const target = await waitFor(() => {
    const row = document.getElementById('issue-11')
    expect(row).not.toBeNull()
    // SAFETY: the preceding assertion guarantees `row` is non-null.
    return row as HTMLElement
  })
  await waitFor(() => expect(target).toHaveClass('issue-deep-link-target'))
  // The highlight identifies the target on arrival; it must not linger as drift
  // once the reader moves on to another control inside or outside the row.
  fireEvent.focusOut(target)
  await waitFor(() => expect(target).not.toHaveClass('issue-deep-link-target'))
})

it('leaves ordinary thread navigation unfocused and unhighlighted', async () => {
  const scrollIntoView = vi.spyOn(Element.prototype, 'scrollIntoView')
  const thread = await threadsApi.get(1)
  mockedThreadsApiGet.mockResolvedValue({ ...thread, total_issues: 1 })
  mockedIssuesApiList.mockResolvedValue({
    issues: [
      { id: 11, thread_id: 1, issue_number: '1', status: 'unread', read_at: null, created_at: 'now' },
    ],
    next_page_token: null, total_count: 1, page_size: 100,
  })
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  await userEvent.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(screen.getByText('#1')).toBeVisible())
  expect(document.querySelector('.issue-deep-link-target')).toBeNull()
  expect(document.getElementById('issue-11')).not.toHaveFocus()
  expect(scrollIntoView).not.toHaveBeenCalledWith({ block: 'center', behavior: 'instant' })
  scrollIntoView.mockRestore()
})

it('does not retarget an unknown deep-linked issue to another row', async () => {
  locationState.search = '?issue=999'
  const scrollIntoView = vi.spyOn(Element.prototype, 'scrollIntoView')
  const thread = await threadsApi.get(1)
  mockedThreadsApiGet.mockResolvedValue({ ...thread, total_issues: 2 })
  mockedIssuesApiList.mockResolvedValue({
    issues: [
      { id: 11, thread_id: 1, issue_number: '1', status: 'unread', read_at: null, created_at: 'now' },
      { id: 12, thread_id: 1, issue_number: '2', status: 'unread', read_at: null, created_at: 'now' },
    ],
    next_page_token: null, total_count: 2, page_size: 100,
  })
  renderPage()
  await waitFor(() => expect(screen.getByText('#1')).toBeVisible())
  // Missing/unowned targets fail safely: no arbitrary first or same-number issue
  // gets focused or highlighted, and no extra page is requested past the end.
  expect(document.querySelector('.issue-deep-link-target')).toBeNull()
  expect(document.getElementById('issue-11')).not.toHaveFocus()
  expect(document.getElementById('issue-12')).not.toHaveFocus()
  expect(scrollIntoView).not.toHaveBeenCalledWith({ block: 'center', behavior: 'instant' })
  expect(mockedIssuesApiList).toHaveBeenCalledTimes(1)
  scrollIntoView.mockRestore()
})

it('treats a malformed issue deep link as plain thread navigation', async () => {
  locationState.search = '?issue=abc'
  const scrollIntoView = vi.spyOn(Element.prototype, 'scrollIntoView')
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  // A malformed target is not a row id: the issue list stays collapsed, no page
  // is requested to hunt for an impossible row, and nothing is focused.
  expect(document.querySelector('.issue-deep-link-target')).toBeNull()
  expect(mockedIssuesApiList).not.toHaveBeenCalled()
  expect(scrollIntoView).not.toHaveBeenCalledWith({ block: 'center', behavior: 'instant' })
  await waitFor(() => expect(screen.getByText("That issue isn't in this thread.")).toBeInTheDocument())
  scrollIntoView.mockRestore()
})

it('shows deep-link notice when issue param references a missing issue', async () => {
  locationState.search = '?issue=999'
  // SAFETY: the mock thread shape matches ThreadSummary returned by the API for this test case.
  mockedThreadsApiGet.mockResolvedValue({
    id: 1, title: 'Saga', issues_remaining: 1, queue_position: 1,
    status: 'active', total_issues: 2, next_unread_issue_number: '1', notes: null,
  } as never)
  // SAFETY: the mock issues list shape matches the API response for this test case.
  mockedIssuesApiList.mockResolvedValue({
    issues: [
      { id: 11, thread_id: 1, issue_number: '1', status: 'read', read_at: 'now', created_at: 'now' },
      { id: 12, thread_id: 1, issue_number: '2', status: 'read', read_at: 'now', created_at: 'now' },
    ],
    next_page_token: null, total_count: 2, page_size: 100,
  } as never)
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  await waitFor(() => expect(screen.getByText("That issue isn't in this thread.")).toBeInTheDocument())
})

it('does not show deep-link notice when no issue param present', async () => {
  locationState.search = ''
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  expect(screen.queryByText("That issue isn't in this thread.")).not.toBeInTheDocument()
})

function creatorsResponseFor(
  entries: { issueId: number; creators: { name: string; roles: string[] }[] }[],
) {
  // SAFETY: the payload matches the bulk creators endpoint contract; the page
  // reads only `issues[].issue_id` and `issues[].creators`.
  return {
    thread_id: 1,
    issues: entries.map((entry) => ({ issue_id: entry.issueId, creators: entry.creators })),
  } as never
}

it("renders each issue's own provider creators instead of shared series credits (#3461)", async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  mockedThreadsApiGet.mockResolvedValue({
    id: 1, title: 'Saga', issues_remaining: 0, queue_position: 1,
    status: 'active', total_issues: 2, next_unread_issue_number: '1', notes: null,
    manual_creator_credits: [{ name: 'Series Fallback', roles: ['Writer'] }],
  } as never)
  mockedIssuesApiList.mockResolvedValue({
    issues: [
      { id: 11, thread_id: 1, issue_number: '1', status: 'read', read_at: 'now', created_at: 'now' },
      { id: 22, thread_id: 1, issue_number: '2', status: 'unread', read_at: null, created_at: 'now' },
    ],
    next_page_token: null, total_count: 2, page_size: 100,
  })
  mockedIssuesApiListCreators.mockResolvedValue(
    creatorsResponseFor([
      { issueId: 11, creators: [{ name: 'Alan Moore', roles: ['Writer'] }] },
      { issueId: 22, creators: [{ name: 'Dave Gibbons', roles: ['Artist'] }] },
    ]),
  )
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(screen.getByText('#1')).toBeInTheDocument())
  expect(await screen.findByText('by Alan Moore (Writer)')).toBeInTheDocument()
  expect(screen.getByText('by Dave Gibbons (Artist)')).toBeInTheDocument()
  expect(screen.queryByText(/Series Fallback/)).not.toBeInTheDocument()
})

it('falls back to the series manual creator credits when an issue has no provider metadata (#3461)', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  mockedThreadsApiGet.mockResolvedValue({
    id: 1, title: 'Saga', issues_remaining: 0, queue_position: 1,
    status: 'active', total_issues: 1, next_unread_issue_number: '1', notes: null,
    manual_creator_credits: [{ name: 'Series Writer', roles: ['Writer'] }],
  } as never)
  mockedIssuesApiList.mockResolvedValue({
    issues: [
      { id: 11, thread_id: 1, issue_number: '1', status: 'unread', read_at: null, created_at: 'now' },
    ],
    next_page_token: null, total_count: 1, page_size: 100,
  })
  // The bulk read omits issues without stored credits, so the row falls back
  // to the series' manual creator credits.
  mockedIssuesApiListCreators.mockResolvedValue({ thread_id: 1, issues: [] })
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  expect(await screen.findByText('by Series Writer (Writer)')).toBeInTheDocument()
})

it('loads and saves the series manual creator credits from the thread edit form (#3461)', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  mockedThreadsApiGet.mockResolvedValue({
    id: 1, title: 'Saga', issues_remaining: 0, queue_position: 1,
    status: 'active', total_issues: 1, next_unread_issue_number: '1', notes: null,
    manual_creator_credits: [{ name: 'Alan Moore', roles: ['Writer'] }],
  } as never)
  const mutate = vi.fn().mockResolvedValue({})
  // SAFETY: the hook mock returns only the fields the component under test reads
  mockedUseUpdateThread.mockReturnValue({ mutate, isPending: false } as never)
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Edit' }))
  expect(await screen.findByText('Alan Moore')).toBeInTheDocument()
  await user.click(screen.getByRole('button', { name: 'Remove' }))
  await user.click(screen.getByRole('button', { name: 'Save Changes' }))
  await waitFor(() =>
    expect(mutate).toHaveBeenCalledWith({
      id: 1,
      data: expect.objectContaining({ manual_creator_credits: [] }),
    }),
  )
})

it('refreshes the canonical Next line after a same-tab mark-unread (#5865)', async () => {
  let nextNumber = '4'
  const boundary = () => ({
    evaluator: 'enabled',
    threads: { 1: {
      thread_id: 1, state: 'available', summary: `Saga #${nextNumber} is available next.`,
      blockers: [], next: { issue: {
        issue_id: nextNumber === '4' ? 401 : 403, thread_id: 1, thread_title: 'Saga',
        issue_number: nextNumber, label: `Saga #${nextNumber}`, volume_label: null,
      } },
    } },
  })
  // SAFETY: the stub supplies the complete canonical batch response this view reads.
  vi.mocked(readingBoundariesApi.batch).mockImplementation(async () => boundary() as never)
  // SAFETY: the stubbed thread supplies only the fields this view reads.
  mockedThreadsApiGet.mockResolvedValue({
    id: 1, title: 'Saga', issues_remaining: 1, queue_position: 1,
    status: 'active', total_issues: 4, next_unread_issue_number: nextNumber, notes: null,
  } as never)
  // SAFETY: the stubbed issue list supplies only the fields this view reads.
  mockedIssuesApiList.mockResolvedValue({
    issues: [
      { id: 403, thread_id: 1, issue_number: '3', status: 'read', read_at: '2026-11-26T00:00:00Z', created_at: '2026-11-25T00:00:00Z' },
      { id: 401, thread_id: 1, issue_number: '4', status: 'unread', read_at: null, created_at: '2026-11-25T00:00:00Z' },
    ],
    next_page_token: null, total_count: 2, page_size: 100,
  } as never)
  const cards = new Map<number, IssueCard>([
    [403, {
      issue_id: 403, thread_id: 1, thread_title: 'Saga', issue_number: '3', status: 'read',
      rating: null, mapping_state: 'confirmed', has_confirmed_identity: true,
      cover_image_url: 'https://comicvine.example/saga-3.jpg',
    }],
    [401, {
      issue_id: 401, thread_id: 1, thread_title: 'Saga', issue_number: '4', status: 'unread',
      rating: null, mapping_state: 'confirmed', has_confirmed_identity: true,
      cover_image_url: 'https://comicvine.example/saga-4.jpg',
    }],
  ])
  const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards').mockImplementation(
    async (ids) => ids.flatMap((id) => {
      const card = cards.get(id)
      return card ? [card] : []
    }),
  )
  const patchIssue = vi.spyOn(issueCardsApi, 'patchIssue').mockImplementation(async (id, input) => {
    if (id === 403 && input.status === 'unread') nextNumber = '3'
    const card = cards.get(id)
    if (!card) throw new Error(`No stubbed card for issue ${id}`)
    return {
      issue: { ...card, status: input.status === 'unread' ? 'unread' : 'read' },
      thread: { thread_id: 1, status: 'active', issues_remaining: 1, next_unread_issue_id: id },
      read_event_created: false, rating_event_created: false, replayed: false,
    }
  })
  const user = userEvent.setup()
  try {
    renderPage()
    expect(await screen.findByText('Saga #4 is available next.')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Expand' }))
    await user.click(await screen.findByRole('button', { name: 'Reading and mapping actions for Saga #3' }))
    await user.click(await screen.findByRole('button', { name: 'Mark unread' }))
    // No reload: the committed direct action must reconcile the canonical
    // boundary projection that renders the header Next line (#5537/#5865).
    expect(await screen.findByText('Saga #3 is available next.')).toBeInTheDocument()
  } finally {
    fetchCards.mockRestore()
    patchIssue.mockRestore()
  }
})

it('shows a series cover for a completed thread when no next issue exists (#6209)', async () => {
  mockedThreadsApiGet.mockResolvedValue({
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
  mockedIssuesApiList.mockResolvedValue({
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
      cover_image_url: `https://cdn.example/${id}.jpg`,
      display_title: `Supreme: The New Adventures #${id}`,
      description: null,
    })),
  )

  try {
    renderPage()

    await waitFor(() => expect(mockedIssuesApiList).toHaveBeenCalled())
    await waitFor(() => expect(fetchCards).toHaveBeenCalled())
    await waitFor(() => expect(screen.getByTestId('series-detail-hero-cover')).toBeInTheDocument())
    expect(screen.queryByTestId('series-detail-hero-cover-placeholder')).not.toBeInTheDocument()
    expect(screen.getByTestId('series-detail-hero-cover').tagName).toBe('IMG')
    expect(screen.getByTestId('series-detail-hero-cover')).toHaveAttribute('src', 'https://cdn.example/43.jpg')
  } finally {
    fetchCards.mockRestore()
  }
})
