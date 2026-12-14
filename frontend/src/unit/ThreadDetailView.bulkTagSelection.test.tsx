import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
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
import { tagsApi, type Tag } from '../services/api-tags'

// #3709: the bulk-tag lifecycle must clear a controlled selection on success,
// retain it on failure, and survive re-render/navigation without resurrecting
// stale state. These fixtures own their own mocks so they stay independent of
// the baselined ThreadDetailView.test.tsx suite.

const navigateSpy = vi.fn()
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
    useNavigate: () => navigateSpy,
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

const bulkSuccess = {
  tag_id: 1,
  target_type: 'Issue' as const,
  requested_ids: [1, 2],
  affected_ids: [1, 2],
  already_ids: [],
  still_inherited_ids: [],
}

function threadRecord(title = 'Saga') {
  return {
    id: 1,
    title,
    issues_remaining: 2,
    queue_position: 1,
    status: 'active',
    total_issues: 2,
    next_unread_issue_number: '1',
    notes: null,
  }
}

beforeEach(() => {
  queryClient.clear()
  routeParams.id = '1'
  locationState.state = undefined
  locationState.search = undefined
  locationState.key = 'initial'
  navigateSpy.mockReset()
  // SAFETY: the mocked update hook only exposes the pending flag and mutate
  // callback this view reads; the real hook's query plumbing is not exercised.
  vi.mocked(useUpdateThread).mockReturnValue({ mutate: vi.fn(), isPending: false } as never)
  // SAFETY: the fixture supplies every Thread field ThreadDetailView reads
  // (id, title, counts, status, next unread issue, notes).
  vi.mocked(threadsApi.get).mockReset().mockResolvedValue(threadRecord() as never)
  vi.mocked(threadsApi.update).mockReset()
  vi.mocked(readingBoundariesApi.batch).mockReset().mockResolvedValue({
    evaluator: 'enabled',
    threads: { 1: { thread_id: 1, state: 'available', summary: 'Available now', blockers: [] } },
  })
  vi.mocked(issuesApi.list).mockReset().mockResolvedValue({
    issues: [
      { id: 1, thread_id: 1, issue_number: '1', status: 'unread', read_at: null, created_at: 'now' },
      { id: 2, thread_id: 1, issue_number: '2', status: 'unread', read_at: null, created_at: 'now' },
    ],
    next_page_token: null,
    total_count: 2,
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
  vi.mocked(tagsApi.threadIssuesEffective).mockReset().mockResolvedValue({ thread_id: 1, issues: [] })
  vi.mocked(tagsApi.list).mockReset().mockResolvedValue({ tags: [bulkTag] })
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

async function selectTwoIssues(user: ReturnType<typeof userEvent.setup>) {
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(screen.getByText('#1')).toBeInTheDocument())
  await user.click(screen.getByRole('button', { name: 'Select' }))
  await user.click(screen.getByRole('checkbox', { name: 'Select issue #1' }))
  await user.click(screen.getByRole('checkbox', { name: 'Select issue #2' }))
}

function expectToolbar() {
  expect(
    screen.getByRole('toolbar', { name: 'Bulk tag editing for 2 selected issues' }),
  ).toBeInTheDocument()
}

function expectBothChecked() {
  expect(screen.getByRole('checkbox', { name: 'Select issue #1' })).toBeChecked()
  expect(screen.getByRole('checkbox', { name: 'Select issue #2' })).toBeChecked()
}

it('clears the selection on success, keeps SELECT actionable, and drops the stale result on a fresh selection (#3709)', async () => {
  vi.mocked(tagsApi.bulkAssign).mockResolvedValue(bulkSuccess)
  const user = userEvent.setup()
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

  await selectTwoIssues(user)
  expectBothChecked()
  await user.click(await screen.findByRole('button', { name: 'Private 1' }))
  await user.click(screen.getByRole('button', { name: 'Add tag to 2' }))

  await waitFor(() => expect(screen.queryByRole('toolbar')).not.toBeInTheDocument())
  expect(screen.getByText('Tagged “Private 1” on 2 of 2 selected issues.')).toBeInTheDocument()
  expect(screen.getByRole('checkbox', { name: 'Select issue #1' })).not.toBeChecked()
  expect(screen.getByRole('checkbox', { name: 'Select issue #2' })).not.toBeChecked()
  // SELECT mode stays armed, so a second bulk op needs no exit/re-entry.
  expect(screen.getByRole('button', { name: 'Done' })).toHaveAttribute('aria-pressed', 'true')

  // Starting a fresh selection retires the completed operation's notice.
  await user.click(screen.getByRole('checkbox', { name: 'Select issue #1' }))
  expect(
    screen.queryByText('Tagged “Private 1” on 2 of 2 selected issues.'),
  ).not.toBeInTheDocument()
  expect(
    screen.getByRole('toolbar', { name: 'Bulk tag editing for 1 selected issue' }),
  ).toBeInTheDocument()
})

it('retains a failed selection and error across a focus-refetch re-render, then clears on retry (#3709)', async () => {
  vi.mocked(tagsApi.bulkAssign)
    .mockRejectedValueOnce({ response: { data: { detail: 'Tag is managed by an admin' } } })
    .mockResolvedValueOnce(bulkSuccess)
  const user = userEvent.setup()
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

  await selectTwoIssues(user)
  await user.click(await screen.findByRole('button', { name: 'Private 1' }))
  await user.click(screen.getByRole('button', { name: 'Add tag to 2' }))

  expect(await screen.findByRole('alert')).toHaveTextContent('Tag is managed by an admin')
  expectToolbar()
  expectBothChecked()

  // A genuine window-focus refetch re-renders the page with a visibly renamed
  // thread record; the failed selection and error must survive it.
  // SAFETY: the renamed fixture keeps the same Thread fields the view reads.
  vi.mocked(threadsApi.get).mockResolvedValue(threadRecord('Saga renamed') as never)
  Object.defineProperty(document, 'visibilityState', { configurable: true, value: 'visible' })
  fireEvent.focus(window)
  await waitFor(() => expect(screen.getByText('Saga renamed')).toBeInTheDocument())
  expect(screen.getByRole('alert')).toHaveTextContent('Tag is managed by an admin')
  expectToolbar()
  expectBothChecked()

  await user.click(screen.getByRole('button', { name: 'Add tag to 2' }))
  await waitFor(() => expect(screen.queryByRole('toolbar')).not.toBeInTheDocument())
  expect(tagsApi.bulkAssign).toHaveBeenCalledTimes(2)
  expect(screen.getByRole('checkbox', { name: 'Select issue #1' })).not.toBeChecked()
  expect(screen.getByRole('checkbox', { name: 'Select issue #2' })).not.toBeChecked()
})

it('resets bulk selection on cross-thread navigation and starts clean on re-entry (#3709)', async () => {
  vi.mocked(tagsApi.bulkAssign).mockResolvedValue(bulkSuccess)
  const user = userEvent.setup()
  const view = renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

  await selectTwoIssues(user)
  expectBothChecked()

  routeParams.id = '2'
  view.rerender(
    <MemoryRouter>
      <ToastProvider>
        <ThreadDetailView />
      </ToastProvider>
    </MemoryRouter>,
  )
  await waitFor(() =>
    expect(screen.getByRole('button', { name: 'Select' })).toBeInTheDocument(),
  )
  expect(screen.queryByRole('checkbox', { name: 'Select issue #1' })).not.toBeInTheDocument()
  expect(screen.getByRole('button', { name: 'Select' })).toHaveAttribute('aria-pressed', 'false')

  routeParams.id = '1'
  view.rerender(
    <MemoryRouter>
      <ToastProvider>
        <ThreadDetailView />
      </ToastProvider>
    </MemoryRouter>,
  )
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(screen.getByText('#1')).toBeInTheDocument())
  await user.click(screen.getByRole('button', { name: 'Select' }))
  expect(screen.getByRole('checkbox', { name: 'Select issue #1' })).not.toBeChecked()
  expect(screen.getByRole('checkbox', { name: 'Select issue #2' })).not.toBeChecked()
  expect(screen.queryByRole('toolbar')).not.toBeInTheDocument()
})

it('preserves a live selection across same-thread ?issue= deep-link navigation (#3709)', async () => {
  const user = userEvent.setup()
  const view = renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

  await selectTwoIssues(user)
  expectBothChecked()

  locationState.search = '?issue=2'
  view.rerender(
    <MemoryRouter>
      <ToastProvider>
        <ThreadDetailView />
      </ToastProvider>
    </MemoryRouter>,
  )
  await waitFor(() =>
    expect(document.querySelector('.issue-deep-link-target')).not.toBeNull(),
  )
  expectBothChecked()
  expectToolbar()
})
