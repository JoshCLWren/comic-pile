import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import DependencyBuilder from '../components/DependencyBuilder'
import { ToastProvider } from '../contexts/ToastProvider'
import type { DependencyBuilderApiDeps } from '../hooks/useDependencies'
import type { Dependency, Issue, IssueListResponse, Thread, ThreadListItem } from '../types'

const dependenciesApi = {
  listThreadDependencies: vi.fn(),
  listBlockedThreadIds: vi.fn(),
  createDependency: vi.fn(),
  deleteDependency: vi.fn(),
  updateDependency: vi.fn(),
}

const threadsApi = {
  list: vi.fn(),
}

const issuesApi = {
  list: vi.fn(),
}

const migrationApi = {
  migrateThread: vi.fn(),
}

const builderApi: DependencyBuilderApiDeps = {
  dependencies: dependenciesApi,
  threads: threadsApi,
  issues: issuesApi,
  migration: migrationApi,
}

const mockedListThreadDependencies = vi.mocked(dependenciesApi.listThreadDependencies)
const mockedListBlockedThreadIds = vi.mocked(dependenciesApi.listBlockedThreadIds)
const mockedListThreads = vi.mocked(threadsApi.list)
const mockedListIssues = vi.mocked(issuesApi.list)

function makeThread(overrides: Partial<Thread> & { id: number; title: string }): Thread {
  // SAFETY: the thread fixture supplies only the fields the dependency list reads
  return {
    status: 'active',
    issues_remaining: 10,
    total_issues: 10,
    queue_position: 1,
    notes: null,
    reading_progress: null,
    next_unread_issue_id: null,
    next_unread_issue_number: '1',
    is_blocked: false,
    blocking_reasons: [],
    ...overrides,
  } as Thread
}

function makeIssue(overrides: Partial<Issue> & { id: number; thread_id: number }): Issue {
  // SAFETY: the issue fixture supplies only the fields the issue picker reads
  return {
    issue_number: String(overrides.id),
    status: 'unread',
    read_at: null,
    created_at: '2026-04-22T00:00:00Z',
    ...overrides,
  } as Issue
}

function buildListResponse(
  issues: Issue[],
  nextPageToken: string | null = null
): IssueListResponse {
  return {
    issues,
    total_count: issues.length,
    page_size: 100,
    next_page_token: nextPageToken,
  }
}

const TARGET_THREAD = makeThread({ id: 1, title: 'Target Thread', queue_position: 1 })
const PREREQ_THREAD = makeThread({
  id: 2,
  title: 'Prereq Thread',
  queue_position: 2,
  issues_remaining: 5,
  total_issues: 5,
})

const LIST_TARGET: ThreadListItem = {
  id: 1,
  title: 'List Target Thread',
  issues_remaining: 1,
  total_issues: 1,
  next_unread_issue_number: '1',
  queue_position: 1,
  status: 'active',
  is_blocked: false,
  blocking_reasons: [],
  last_activity_at: null,
  notes: null,
  created_at: '2026-01-01T00:00:00Z',
  manual_creator_credits: [],
  tags: [],
}

function renderBuilder(thread: Thread | ThreadListItem = TARGET_THREAD) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  return render(
    <QueryClientProvider client={client}>
      <ToastProvider>
        <DependencyBuilder
          thread={thread}
          isOpen
          onClose={() => {}}
          api={builderApi}
        />
      </ToastProvider>
    </QueryClientProvider>,
  )
}

async function selectPrerequisiteThread() {
  const user = userEvent.setup()
  const searchInput = screen.getByPlaceholderText(/Type at least 2 characters/i)
  await user.type(searchInput, 'Pre')
  const candidate = await screen.findByRole('button', { name: /Prereq Thread/i })
  await user.click(candidate)
}

beforeEach(() => {
  vi.clearAllMocks()
  mockedListThreadDependencies.mockResolvedValue({
    blocking: [],
    blocked_by: [],
  })
  mockedListBlockedThreadIds.mockResolvedValue([])
  mockedListThreads.mockResolvedValue({
    threads: [PREREQ_THREAD],
    next_page_token: null,
  })
})

describe('DependencyBuilder issue selection', () => {
  it('explains that issue dependencies block only when the target issue is next unread', async () => {
    mockedListIssues.mockResolvedValue(buildListResponse([]))

    renderBuilder()

    expect(
      await screen.findByText(/blocks only when the target issue becomes next unread/i)
    ).toBeInTheDocument()
  })

  it('handles a canonical list-item target without detail-only fields', async () => {
    const listDependency: Dependency = {
      id: 9,
      source_thread_id: PREREQ_THREAD.id,
      target_thread_id: LIST_TARGET.id,
      source_issue_id: null,
      target_issue_id: null,
      is_issue_level: false,
      source_label: 'Prereq Thread',
      target_label: 'List Target Thread',
      created_at: '2026-01-01T00:00:00Z',
      target_issue_thread_id: LIST_TARGET.id,
    }
    mockedListThreadDependencies.mockResolvedValue({ blocking: [listDependency], blocked_by: [] })
    mockedListIssues.mockResolvedValue(
      buildListResponse([
        makeIssue({ id: 201, thread_id: PREREQ_THREAD.id, issue_number: '1' }),
        makeIssue({ id: 101, thread_id: LIST_TARGET.id, issue_number: '1' }),
      ]),
    )

    renderBuilder(LIST_TARGET)

    expect(
      await screen.findByRole('dialog', { name: /Read first: List Target Thread/i }),
    ).toBeInTheDocument()
    await userEvent.setup().click(
      await screen.findByRole('button', { name: /view reading order/i }),
    )
    expect(await screen.findByText(/Reading position/i)).toBeInTheDocument()
    await selectPrerequisiteThread()
    expect(await screen.findByLabelText(/Issue to read first/i)).toBeInTheDocument()
    expect(screen.getByLabelText(/Target issue/i)).toBeInTheDocument()
  })

  it('fetches source and target issues with status=unread filter', async () => {
    mockedListIssues.mockResolvedValue(buildListResponse([]))
    renderBuilder()

    await selectPrerequisiteThread()

    await waitFor(() => {
      expect(mockedListIssues).toHaveBeenCalled()
    })

    for (const call of mockedListIssues.mock.calls) {
      const params = call[1]
      expect(params).toMatchObject({ status: 'unread', page_size: 100 })
    }
  })

  it('follows pagination tokens until all unread issues are loaded', async () => {
    const prereqPage1 = [
      makeIssue({ id: 201, thread_id: PREREQ_THREAD.id, issue_number: '1' }),
      makeIssue({ id: 202, thread_id: PREREQ_THREAD.id, issue_number: '2' }),
    ]
    const prereqPage2 = [
      makeIssue({ id: 203, thread_id: PREREQ_THREAD.id, issue_number: '3' }),
    ]
    const targetIssues = [
      makeIssue({ id: 101, thread_id: TARGET_THREAD.id, issue_number: '1' }),
    ]

    mockedListIssues.mockImplementation(
      async (threadId: number, params?: { page_token?: string }) => {
        if (threadId === PREREQ_THREAD.id) {
          return params?.page_token
            ? buildListResponse(prereqPage2)
            : buildListResponse(prereqPage1, 'page-2')
        }
        return buildListResponse(targetIssues)
      },
    )

    renderBuilder()
    await selectPrerequisiteThread()

    const sourceSelect = await screen.findByLabelText(/Issue to read first/i)
    await waitFor(() => {
      // 3 unread issues + 1 "Select an issue" placeholder
      expect(sourceSelect.querySelectorAll('option').length).toBe(4)
    })

    const prereqCalls = mockedListIssues.mock.calls.filter((c) => c[0] === PREREQ_THREAD.id)
    expect(prereqCalls).toHaveLength(2)
    expect(prereqCalls[1][1]).toMatchObject({ page_token: 'page-2' })
  })

  it('does not request read issues and does not render them', async () => {
    const unreadIssue = makeIssue({
      id: 201,
      thread_id: PREREQ_THREAD.id,
      issue_number: '1',
    })

    mockedListIssues.mockImplementation(async (threadId: number) => {
      if (threadId === PREREQ_THREAD.id) {
        return buildListResponse([unreadIssue])
      }
      return buildListResponse([
        makeIssue({ id: 101, thread_id: TARGET_THREAD.id, issue_number: '1' }),
      ])
    })

    renderBuilder()
    await selectPrerequisiteThread()

    const sourceSelect = await screen.findByLabelText(/Issue to read first/i)
    await waitFor(() => {
      expect(sourceSelect.querySelectorAll('option').length).toBeGreaterThan(1)
    })

    const optionLabels = Array.from(sourceSelect.querySelectorAll('option')).map(
      (o) => o.textContent ?? ''
    )
    expect(optionLabels.some((label) => label.includes('#1'))).toBe(true)
    expect(optionLabels.every((label) => !label.includes('✅'))).toBe(true)

    const readCalls = mockedListIssues.mock.calls.filter((c) => c[1]?.status === 'read')
    expect(readCalls).toHaveLength(0)
  })
})
