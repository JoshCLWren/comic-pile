import { type PropsWithChildren, type ReactElement } from 'react'
import { act, cleanup, fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { threadsApi } from '../services/api-threads'
import { dependenciesApi } from '../services/api-dependencies'
import { migrationApi } from '../services/api-migration'
import { issuesApi } from '../services/api-issues'
import { ToastContext, type ToastContextType } from '../contexts/ToastContext'
import type { Dependency, IssueListResponse, Thread, ThreadListItem, ThreadListResponse } from '../types'
import { cast } from '../utils/cast'
import DependencyBuilder from '../components/DependencyBuilder'

const api = {
  dependenciesApi: vi.mocked(dependenciesApi, { deep: true }),
  threadsApi: vi.mocked(threadsApi, { deep: true }),
  issuesApi: vi.mocked(issuesApi, { deep: true }),
  migrationApi: vi.mocked(migrationApi, { deep: true }),
}

const toast = {
  toasts: [],
  showToast: vi.fn(() => 'toast'),
  removeToast: vi.fn(),
}

function ToastStubProvider({ children }: PropsWithChildren) {
  return <ToastContext.Provider value={cast<ToastContextType>(toast)}>{children}</ToastContext.Provider>
}

function renderBuilder(ui: ReactElement) {
  return render(ui, { wrapper: ToastStubProvider })
}

const thread: Thread = { id: 1, title: 'Target', issues_remaining: 1, total_issues: 3, next_unread_issue_id: null, reading_progress: null, queue_position: 1, status: 'active', is_blocked: false, blocking_reasons: [], last_rating: null, last_activity_at: null, notes: null, is_test: false, created_at: 'now', manual_creator_credits: [] }
// The list endpoint returns the canonical list-item contract; the detail-only
// fields on `thread` are ignored by its consumers.
const listThread: ThreadListItem = { ...thread, manual_creator_credits: [], tags: [] }
const dependency: Dependency = { id: 4, source_thread_id: 2, target_thread_id: 1, source_issue_id: null, target_issue_id: null, is_issue_level: false, source_label: 'Source', target_label: 'Target', created_at: 'now' }

describe('DependencyBuilder', () => {
  beforeEach(() => {
    vi.spyOn(dependenciesApi, 'listThreadDependencies').mockResolvedValue({ blocking: [], blocked_by: [] })
    vi.spyOn(dependenciesApi, 'listBlockedThreadIds').mockResolvedValue([])
    // SAFETY: mock payload supplies only the fields this test asserts
    vi.spyOn(dependenciesApi, 'createDependency').mockResolvedValue({} as never)
    vi.spyOn(dependenciesApi, 'deleteDependency').mockResolvedValue({ message: 'Dependency deleted' })
    // SAFETY: mock payload supplies only the fields this test asserts
    vi.spyOn(dependenciesApi, 'updateDependency').mockResolvedValue({} as never)
    vi.spyOn(threadsApi, 'list').mockResolvedValue({ threads: [], next_page_token: null, active_count: 0 })
    vi.spyOn(issuesApi, 'list').mockResolvedValue({ issues: [], total_count: 0, page_size: 100, next_page_token: null })
    // SAFETY: mock payload supplies only the fields this test asserts
    vi.spyOn(migrationApi, 'migrateThread').mockResolvedValue({} as never)
  })

  afterEach(() => {
    vi.restoreAllMocks()
    vi.useRealTimers()
    cleanup()
  })

  it('does not load or render content when closed or missing a thread', () => {
    const { container } = renderBuilder(<DependencyBuilder thread={null} isOpen={false} onClose={vi.fn()} />)
    expect(container).toBeEmptyDOMElement()
    expect(api.dependenciesApi.listThreadDependencies).not.toHaveBeenCalled()
    renderBuilder(<DependencyBuilder thread={null} isOpen onClose={vi.fn()} />)
    expect(screen.getByRole('dialog')).toBeInTheDocument()
  })

  it('shows dependency loading and request errors', async () => {
    api.dependenciesApi.listThreadDependencies.mockRejectedValueOnce(new Error('load failed'))
    // SAFETY: test fixture supplies only the fields the component reads
    renderBuilder(<DependencyBuilder thread={thread as never} isOpen onClose={vi.fn()} />)
    await waitFor(() => expect(screen.getByText('load failed')).toBeInTheDocument())
    api.dependenciesApi.listThreadDependencies.mockResolvedValue({ blocking: [], blocked_by: [] })
  })

  it('searches, selects, loads issues, creates dependencies, and opens views', async () => {
    api.dependenciesApi.listThreadDependencies.mockResolvedValue({ blocking: [], blocked_by: [] })
    api.threadsApi.list.mockResolvedValue({ threads: [{ ...listThread, id: 2, title: 'Prerequisite', total_issues: 2 }], next_page_token: null, active_count: 0 })
    api.issuesApi.list.mockResolvedValue({ issues: [{ id: 8, thread_id: 2, issue_number: '1', status: 'unread', read_at: null, created_at: 'now' }], total_count: 1, page_size: 100, next_page_token: null })
    api.dependenciesApi.createDependency.mockResolvedValue({ ...dependency, warning: 'dependency warning' })
    const user = userEvent.setup(); const changed = vi.fn()
    // SAFETY: test fixture supplies only the fields the component reads
    renderBuilder(<DependencyBuilder thread={thread as never} isOpen onClose={vi.fn()} onChanged={changed} />)
    await waitFor(() => expect(screen.getByText('No read-first links yet.')).toBeInTheDocument())
    await user.type(screen.getByLabelText('Search series to read first'), 'Pre')
    await waitFor(() => expect(screen.getByRole('button', { name: /Prerequisite/ })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: /Prerequisite/ }))
    await waitFor(() => expect(screen.getByLabelText('Issue to read first')).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: /Block issue/ }))
    await waitFor(() => expect(api.dependenciesApi.createDependency).toHaveBeenCalled())
    expect(toast.showToast).toHaveBeenCalledWith('dependency warning', 'warning')
    expect(changed).toHaveBeenCalled()
  })

  it('renders existing dependency rows and undo deletion', async () => {
    api.dependenciesApi.listThreadDependencies.mockResolvedValue({ blocking: [dependency], blocked_by: [dependency] })
    // SAFETY: test fixture supplies only the fields the component reads
    renderBuilder(<DependencyBuilder thread={thread as never} isOpen onClose={vi.fn()} />)
    await waitFor(() => expect(screen.getAllByText('Source').length).toBeGreaterThan(0))
    const remove = screen.getAllByRole('button', { name: 'Remove' })[0]
    fireEvent.click(remove)
    await waitFor(() => expect(toast.showToast).toHaveBeenCalled())
    // SAFETY: mock call shape is controlled by the test
    const call = cast<[string, string, { onClick?: () => void }]>(toast.showToast.mock.calls.at(-1))
    const action = call[2]?.onClick
    act(() => action?.())
    expect(toast.removeToast).toHaveBeenCalled()
  })

  it('covers reading-order tabs, graph loading, note editing, and deletion commit', async () => {
    const withNote = { ...dependency, note: 'Read this first' }
    api.dependenciesApi.listThreadDependencies.mockResolvedValue({ blocking: [withNote], blocked_by: [withNote] })
    api.dependenciesApi.listBlockedThreadIds.mockResolvedValue([1])
    api.threadsApi.list.mockResolvedValue({ threads: [listThread, { ...listThread, id: 2, title: 'Source' }], next_page_token: null, active_count: 0 })
    api.dependenciesApi.deleteDependency.mockResolvedValue({ message: 'Dependency deleted' })
    api.dependenciesApi.updateDependency.mockResolvedValue({ ...withNote, note: 'Updated' })
    const user = userEvent.setup()
    // SAFETY: test fixture supplies only the fields the component reads
    renderBuilder(<DependencyBuilder thread={thread as never} isOpen onClose={vi.fn()} />)
    await waitFor(() => expect(screen.getByRole('button', { name: /view reading order/i })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: /view reading order/i }))
    expect(screen.getByRole('tab', { name: 'Timeline' })).toHaveAttribute('aria-selected', 'true')
    await user.click(screen.getByRole('tab', { name: 'Flowchart' }))
    await waitFor(() => expect(screen.getByTestId('flowchart-container')).toBeInTheDocument())
    await user.click(screen.getByRole('tab', { name: 'Timeline' }))
    screen.getByRole('tab', { name: 'Flowchart' }).focus()
    fireEvent.keyDown(screen.getByRole('tablist'), { key: 'ArrowRight' })
    fireEvent.keyDown(screen.getByRole('tablist'), { key: 'ArrowLeft' })
    fireEvent.keyDown(screen.getByRole('tablist'), { key: 'End' })
    fireEvent.keyDown(screen.getByRole('tablist'), { key: 'Home' })
    expect(screen.getByRole('tab', { name: 'Timeline' })).toHaveFocus()

    await user.click(screen.getAllByRole('button', { name: /edit note/i })[0]!)
    const noteInput = screen.getAllByPlaceholderText('Add a note...')[0]!
    await user.clear(noteInput)
    await user.type(noteInput, 'Updated')
    await user.click(screen.getAllByRole('button', { name: 'Save' })[0]!)
    await waitFor(() => expect(api.dependenciesApi.updateDependency).toHaveBeenCalledWith(4, 'Updated'))

    vi.useFakeTimers()
    fireEvent.click(screen.getAllByRole('button', { name: 'Remove' })[0]!)
    await act(async () => vi.advanceTimersByTime(5000))
    await act(async () => await Promise.resolve())
    expect(api.dependenciesApi.deleteDependency).toHaveBeenCalledWith(4)
    vi.useRealTimers()
  })

  it('validates and completes inline migration for an unmigrated prerequisite', async () => {
    api.dependenciesApi.listThreadDependencies.mockResolvedValue({ blocking: [], blocked_by: [] })
    api.threadsApi.list.mockResolvedValue({ threads: [{ ...listThread, id: 2, title: 'Unmigrated', total_issues: null }], next_page_token: null, active_count: 0 })
    api.migrationApi.migrateThread.mockResolvedValue({ ...thread, id: 2, title: 'Unmigrated', total_issues: 5 })
    const user = userEvent.setup()
    // SAFETY: test fixture supplies only the fields the component reads
    renderBuilder(<DependencyBuilder thread={thread as never} isOpen onClose={vi.fn()} />)
    await user.type(screen.getByLabelText('Search series to read first'), 'Unm')
    await waitFor(() => expect(screen.getByRole('button', { name: /Unmigrated/ })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: /Unmigrated/ }))
    await user.click(screen.getByRole('button', { name: 'Migrate Now' }))
    fireEvent.submit(screen.getByRole('button', { name: 'Migrate' }).closest('form')!)
    expect(screen.getByText('Both fields are required for migration.')).toBeInTheDocument()
    await user.type(screen.getByLabelText('Last issue read'), '1')
    await user.type(screen.getByLabelText('Total issues'), '5')
    await user.click(screen.getByRole('button', { name: 'Migrate' }))
    await waitFor(() => expect(api.migrationApi.migrateThread).toHaveBeenCalledWith(2, { last_issue_read: 1, total_issues: 5 }))
  })

  it('handles empty searches, search errors, issue pagination, and save errors', async () => {
    api.dependenciesApi.listThreadDependencies.mockResolvedValue({ blocking: [], blocked_by: [] })
    api.threadsApi.list.mockRejectedValueOnce(new Error('search failed'))
    api.issuesApi.list
      .mockResolvedValueOnce({ issues: [{ id: 8, thread_id: 2, issue_number: '1', status: 'unread', read_at: null, created_at: 'now' }], total_count: 1, page_size: 100, next_page_token: 'next' })
      .mockResolvedValueOnce({ issues: [{ id: 9, thread_id: 2, issue_number: '2', status: 'unread', read_at: null, created_at: 'now' }], total_count: 1, page_size: 100, next_page_token: 'next' })
    const user = userEvent.setup()
    // SAFETY: test fixture supplies only the fields the component reads
    renderBuilder(<DependencyBuilder thread={thread as never} isOpen onClose={vi.fn()} />)
    await user.type(screen.getByLabelText('Search series to read first'), 'x')
    expect(screen.queryByText('No matching series found.')).not.toBeInTheDocument()
    await user.type(screen.getByLabelText('Search series to read first'), 'y')
    await waitFor(() => expect(screen.getByText('search failed')).toBeInTheDocument())

    api.threadsApi.list.mockResolvedValue({ threads: [{ ...listThread, id: 2, title: 'Prerequisite', total_issues: 3 }], next_page_token: null, active_count: 0 })
    await user.clear(screen.getByLabelText('Search series to read first'))
    await user.type(screen.getByLabelText('Search series to read first'), 'Pre')
    await waitFor(() => expect(screen.getByRole('button', { name: /Prerequisite/ })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: /Prerequisite/ }))
    await waitFor(() => expect(screen.getByLabelText('Issue to read first')).toBeInTheDocument())
    expect(screen.getByRole('option', { name: '#2' })).toBeInTheDocument()
    api.dependenciesApi.createDependency.mockRejectedValueOnce(new Error('save failed'))
    await user.click(screen.getByRole('button', { name: /Block issue/ }))
    await waitFor(() => expect(screen.getByText('save failed')).toBeInTheDocument())
  })

  it('ignores stale search and issue responses after the builder is closed', async () => {
    let resolveThreads!: (value: ThreadListResponse) => void
    let resolveIssues!: (value: IssueListResponse) => void
    api.dependenciesApi.listThreadDependencies.mockResolvedValue({ blocking: [], blocked_by: [] })
    api.threadsApi.list.mockReturnValue(new Promise((resolve) => { resolveThreads = resolve }))
    const user = userEvent.setup()
    // SAFETY: test fixture supplies only the fields the component reads
    const { rerender } = renderBuilder(<DependencyBuilder thread={thread as never} isOpen onClose={vi.fn()} />)
    await user.type(screen.getByLabelText('Search series to read first'), 'late')
    await waitFor(() => expect(api.threadsApi.list).toHaveBeenCalled())
    // SAFETY: test fixture provides only the fields the component reads
    rerender(<DependencyBuilder thread={thread as never} isOpen={false} onClose={vi.fn()} />)
    resolveThreads({ threads: [], next_page_token: null, active_count: 0 })
    await Promise.resolve()

    api.threadsApi.list.mockResolvedValue({ threads: [{ ...listThread, id: 2, title: 'Source', total_issues: 2 }], next_page_token: null, active_count: 0 })
    api.issuesApi.list.mockReturnValue(new Promise((resolve) => { resolveIssues = resolve }))
    // SAFETY: test fixture provides only the fields the component reads
    rerender(<DependencyBuilder thread={thread as never} isOpen onClose={vi.fn()} />)
    await user.type(screen.getByLabelText('Search series to read first'), 'Source')
    await waitFor(() => expect(screen.getByRole('button', { name: /Source/ })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: /Source/ }))
    // SAFETY: test fixture provides only the fields the component reads
    rerender(<DependencyBuilder thread={thread as never} isOpen={false} onClose={vi.fn()} />)
    resolveIssues({ issues: [], total_count: 0, page_size: 100, next_page_token: null })
    await Promise.resolve()
  })

  it('handles note validation, cancellation, and update failures', async () => {
    const noted = { ...dependency, note: 'Existing note' }
    api.dependenciesApi.listThreadDependencies.mockResolvedValue({ blocking: [noted], blocked_by: [] })
    api.dependenciesApi.updateDependency.mockRejectedValueOnce(new Error('note failed'))
    const user = userEvent.setup()
    // SAFETY: test fixture supplies only the fields the component reads
    renderBuilder(<DependencyBuilder thread={thread as never} isOpen onClose={vi.fn()} />)
    await waitFor(() => expect(screen.getByText('Existing note')).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: 'Edit note' }))
    const input = screen.getByPlaceholderText('Add a note...')
    await user.clear(input)
    await user.type(input, 'Changed')
    await user.click(screen.getByRole('button', { name: 'Save' }))
    await waitFor(() => expect(screen.getByText('note failed')).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: 'Cancel' }))
  })

  it('prevents duplicate issue dependencies and rejects an unmigrated target', async () => {
    const issueDependency = {
      ...dependency, source_issue_id: 8, target_issue_id: 9, is_issue_level: true,
      source_label: 'Source #1', target_label: 'Target #1',
    }
    api.dependenciesApi.listThreadDependencies.mockResolvedValue({ blocking: [issueDependency], blocked_by: [] })
    api.threadsApi.list.mockResolvedValue({ threads: [{ ...listThread, id: 2, title: 'Source', total_issues: 2 }], next_page_token: null, active_count: 0 })
    api.issuesApi.list
      .mockResolvedValueOnce({ issues: [{ id: 8, thread_id: 2, issue_number: '1', status: 'unread', read_at: null, created_at: 'now' }], total_count: 1, page_size: 100, next_page_token: null })
      .mockResolvedValueOnce({ issues: [{ id: 9, thread_id: 1, issue_number: '1', status: 'unread', read_at: null, created_at: 'now' }], total_count: 1, page_size: 100, next_page_token: null })
    const user = userEvent.setup()
    // SAFETY: test fixture supplies only the fields the component reads
    renderBuilder(<DependencyBuilder thread={thread as never} isOpen onClose={vi.fn()} />)
    await user.type(screen.getByLabelText('Search series to read first'), 'Source')
    await waitFor(() => expect(screen.getByRole('button', { name: /Source/ })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: /Source/ }))
    await waitFor(() => expect(screen.getByRole('button', { name: /Already added/ })).toBeDisabled())

    cleanup()
    api.dependenciesApi.listThreadDependencies.mockResolvedValue({ blocking: [], blocked_by: [] })
    api.issuesApi.list
      .mockResolvedValueOnce({ issues: [{ id: 8, thread_id: 2, issue_number: '1', status: 'unread', read_at: null, created_at: 'now' }], total_count: 1, page_size: 100, next_page_token: null })
      .mockResolvedValueOnce({ issues: [{ id: 9, thread_id: 1, issue_number: '1', status: 'unread', read_at: null, created_at: 'now' }], total_count: 1, page_size: 100, next_page_token: null })
    // SAFETY: test fixture supplies only the fields the component reads
    renderBuilder(<DependencyBuilder thread={{ ...thread, total_issues: null } as never} isOpen onClose={vi.fn()} />)
    api.threadsApi.list.mockResolvedValue({ threads: [{ ...listThread, id: 2, title: 'Unmigrated', total_issues: 2 }], next_page_token: null, active_count: 0 })
    await user.type(screen.getByLabelText('Search series to read first'), 'Unm')
    await waitFor(() => expect(screen.getByRole('button', { name: /Unmigrated/ })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: /Unmigrated/ }))
    await waitFor(() => expect(screen.getByRole('button', { name: /Block issue/ })).toBeEnabled())
    await user.click(screen.getByRole('button', { name: /Block issue/ }))
    expect(screen.getByText(/Target series must be migrated/)).toBeInTheDocument()
  })

  it('builds issue graph nodes, handles duplicate dependencies, and reports graph failures', async () => {
    const issueDependency = {
      ...dependency,
      source_thread_id: 2,
      target_thread_id: 1,
      source_issue_id: 8,
      target_issue_id: 9,
      source_issue_thread_id: 2,
      target_issue_thread_id: 1,
      source_label: 'Source #1',
      target_label: 'Target #2',
      is_issue_level: true,
    }
    api.dependenciesApi.listThreadDependencies.mockResolvedValue({ blocking: [issueDependency, { ...issueDependency, id: 5 }], blocked_by: [] })
    api.dependenciesApi.listBlockedThreadIds.mockResolvedValue([1, 2])
    api.threadsApi.list.mockResolvedValue({ threads: [listThread, { ...listThread, id: 2, title: 'Source', total_issues: 4 }], next_page_token: null, active_count: 0 })
    api.issuesApi.list
      .mockResolvedValueOnce({ issues: [{ id: 8, thread_id: 2, issue_number: '1', status: 'unread', read_at: null, created_at: 'now' }], total_count: 1, page_size: 100, next_page_token: null })
      .mockResolvedValueOnce({ issues: [{ id: 9, thread_id: 1, issue_number: '2', status: 'unread', read_at: null, created_at: 'now' }], total_count: 1, page_size: 100, next_page_token: null })
    const user = userEvent.setup()
    // SAFETY: test fixture supplies only the fields the component reads
    renderBuilder(<DependencyBuilder thread={thread as never} isOpen onClose={vi.fn()} />)
    await waitFor(() => expect(screen.getByRole('button', { name: /view reading order/i })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: /view reading order/i }))
    await user.click(screen.getByRole('tab', { name: 'Flowchart' }))
    await waitFor(() => expect(screen.getByTestId('flowchart-container')).toBeInTheDocument())
    await user.click(screen.getAllByRole('button', { name: /remove/i })[0]!)
    expect(toast.showToast).toHaveBeenCalled()
  })

  it('builds thread-level flowchart edges and related thread context', async () => {
    const threadDependency = {
      ...dependency,
      source_thread_id: 2,
      target_thread_id: 1,
      source_issue_id: null,
      target_issue_id: null,
      is_issue_level: false,
      source_label: 'Source thread',
      target_label: 'Target thread',
    }
    api.dependenciesApi.listThreadDependencies.mockResolvedValue({ blocking: [threadDependency], blocked_by: [] })
    api.dependenciesApi.listBlockedThreadIds.mockResolvedValue([1])
    api.threadsApi.list.mockResolvedValue({ threads: [listThread, { ...listThread, id: 2, title: 'Source thread' }], next_page_token: null, active_count: 0 })
    const user = userEvent.setup()
    // SAFETY: test fixture supplies only the fields the component reads
    renderBuilder(<DependencyBuilder thread={thread as never} isOpen onClose={vi.fn()} />)
    await waitFor(() => expect(screen.getByRole('button', { name: /view reading order/i })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: /view reading order/i }))
    await user.click(screen.getByRole('tab', { name: 'Flowchart' }))
    await waitFor(() => expect(screen.getByTestId('flowchart-container')).toBeInTheDocument())
  })

  it('rejects invalid inline migration values and recovers from migration/delete errors', async () => {
    api.dependenciesApi.listThreadDependencies.mockResolvedValue({ blocking: [], blocked_by: [] })
    api.threadsApi.list.mockResolvedValue({ threads: [{ ...listThread, id: 2, title: 'Unmigrated', total_issues: null }], next_page_token: null, active_count: 0 })
    api.migrationApi.migrateThread.mockRejectedValueOnce(new Error('migration failed'))
    const user = userEvent.setup()
    // SAFETY: test fixture supplies only the fields the component reads
    renderBuilder(<DependencyBuilder thread={thread as never} isOpen onClose={vi.fn()} />)
    await user.type(screen.getByLabelText('Search series to read first'), 'Unm')
    await waitFor(() => expect(screen.getByRole('button', { name: /Unmigrated/ })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: /Unmigrated/ }))
    await user.click(screen.getByRole('button', { name: 'Migrate Now' }))
    await user.type(screen.getByLabelText('Last issue read'), '99')
    await user.type(screen.getByLabelText('Total issues'), '2')
    await user.click(screen.getByRole('button', { name: 'Migrate' }))
    await waitFor(() => expect(screen.getByText(/Invalid migration values/)).toBeInTheDocument())
    await user.clear(screen.getByLabelText('Last issue read'))
    await user.type(screen.getByLabelText('Last issue read'), '1')
    await user.click(screen.getByRole('button', { name: 'Migrate' }))
    await waitFor(() => expect(screen.getByText('migration failed')).toBeInTheDocument())
  })
  it('handles flowchart loading failures and unread-issue loading failures', async () => {
    api.dependenciesApi.listThreadDependencies.mockResolvedValue({ blocking: [dependency], blocked_by: [] })
    api.dependenciesApi.listBlockedThreadIds.mockResolvedValue([])
    api.threadsApi.list.mockRejectedValueOnce(new Error('graph failed'))
    const user = userEvent.setup()
    // SAFETY: test fixture supplies only the fields the component reads
    renderBuilder(<DependencyBuilder thread={thread as never} isOpen onClose={vi.fn()} />)
    await waitFor(() => expect(screen.getByRole('button', { name: /view reading order/i })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: /view reading order/i }))
    await user.click(screen.getByRole('tab', { name: 'Flowchart' }))
    // Error should be handled gracefully without console.error
    // The UI should remain functional and show error state via React Query

    api.threadsApi.list.mockResolvedValue({ threads: [{ ...listThread, id: 2, title: 'Unread source', total_issues: 3 }], next_page_token: null, active_count: 0 })
    api.issuesApi.list.mockRejectedValue(new Error('issues failed'))
    await user.type(screen.getByLabelText('Search series to read first'), 'Unread')
    await waitFor(() => expect(screen.getByRole('button', { name: /Unread source/ })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: /Unread source/ }))
    await waitFor(() => expect(api.issuesApi.list).toHaveBeenCalled())
  })

  it('keeps the graph usable when blocked-id and issue context requests fail', async () => {
    const incompleteIssueDependency = {
      ...dependency,
      source_issue_id: 8,
      target_issue_id: 9,
      source_issue_thread_id: null,
      target_issue_thread_id: null,
      source_label: null,
      target_label: null,
      is_issue_level: true,
    }
    api.dependenciesApi.listThreadDependencies.mockResolvedValue({ blocking: [incompleteIssueDependency], blocked_by: [] })
    api.dependenciesApi.listBlockedThreadIds.mockRejectedValueOnce(new Error('blocked ids failed'))
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {})
    const user = userEvent.setup()
    // SAFETY: test fixture supplies only the fields the component reads
    renderBuilder(<DependencyBuilder thread={thread as never} isOpen onClose={vi.fn()} />)
    await waitFor(() => expect(screen.getByRole('button', { name: /view reading order/i })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: /view reading order/i }))
    await user.click(screen.getByRole('tab', { name: 'Flowchart' }))
    await waitFor(() => expect(screen.getByTestId('flowchart-empty')).toBeInTheDocument())
    errorSpy.mockRestore()
  })

  it('covers thread-level labels, duplicate issue dependencies, and missing issue choices', async () => {
    api.dependenciesApi.listThreadDependencies.mockResolvedValue({
      blocking: [{ ...dependency, id: 12, source_issue_id: null, target_issue_id: null, source_label: null, target_label: null, source_thread_id: 2, target_thread_id: 1 }],
      blocked_by: [{ ...dependency, id: 13, source_issue_id: null, target_issue_id: null, source_label: null, target_label: null, source_thread_id: 2, target_thread_id: 1 }],
    })
    api.threadsApi.list.mockResolvedValue({ threads: [{ ...listThread, id: 2, title: 'Prerequisite', total_issues: 2 }], next_page_token: null, active_count: 0 })
    api.issuesApi.list.mockResolvedValue({ issues: [], total_count: 0, page_size: 100, next_page_token: null })
    const user = userEvent.setup()
    // SAFETY: test fixture supplies only the fields the component reads
    renderBuilder(<DependencyBuilder thread={thread as never} isOpen onClose={vi.fn()} />)
    await waitFor(() => expect(screen.getAllByRole('button', { name: 'Remove' }).length).toBe(2))
    await user.type(screen.getByLabelText('Search series to read first'), 'Pre')
    await waitFor(() => expect(screen.getByRole('button', { name: /Prerequisite/ })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: /Prerequisite/ }))
    await waitFor(() => expect(screen.getByLabelText('Issue to read first')).toBeInTheDocument())
    expect(screen.getAllByText('No unread issues available').length).toBeGreaterThan(0)
  })

  it('searches without a current thread and renders dependency label fallbacks', async () => {
    api.dependenciesApi.listThreadDependencies.mockResolvedValue({ blocking: [], blocked_by: [] })
    api.threadsApi.list.mockResolvedValue({ threads: [{ ...listThread, id: 2, title: 'Standalone' }], next_page_token: null, active_count: 0 })
    const user = userEvent.setup()
    renderBuilder(<DependencyBuilder thread={null} isOpen onClose={vi.fn()} />)
    await user.type(screen.getByLabelText('Search series to read first'), 'Sta')
    await waitFor(() => expect(screen.getByRole('button', { name: /Standalone/ })).toBeInTheDocument())
  })

  it('shows empty unread issue selectors after a successful empty issue response', async () => {
    api.dependenciesApi.listThreadDependencies.mockResolvedValue({
      blocking: [{ ...dependency, source_label: null, target_label: null, target_issue_id: 9 }],
      blocked_by: [{ ...dependency, source_label: null, target_label: null, source_issue_id: 8 }],
    })
    api.threadsApi.list.mockResolvedValue({ threads: [{ ...listThread, id: 2, title: 'No unread', total_issues: 3 }], next_page_token: null, active_count: 0 })
    api.issuesApi.list.mockResolvedValue({ issues: [], total_count: 0, page_size: 100, next_page_token: null })
    const user = userEvent.setup()
    // SAFETY: test fixture supplies only the fields the component reads
    renderBuilder(<DependencyBuilder thread={thread as never} isOpen onClose={vi.fn()} />)
    await user.type(screen.getByLabelText('Search series to read first'), 'No ')
    await waitFor(() => expect(screen.getByRole('button', { name: /No unread/ })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: /No unread/ }))
    await waitFor(() => expect(screen.getAllByRole('option', { name: /No unread issues available/ })).toHaveLength(2))
    api.dependenciesApi.listBlockedThreadIds.mockResolvedValue([])
    api.threadsApi.list.mockResolvedValue({ threads: [listThread, { ...listThread, id: 2, title: 'No unread' }], next_page_token: null, active_count: 0 })
    await user.click(screen.getByRole('button', { name: /view reading order/i }))
    await user.click(screen.getByRole('tab', { name: 'Flowchart' }))
    await waitFor(() => expect(screen.getByTestId('flowchart-container')).toBeInTheDocument())
  })

  it('shows the searching state while a thread search is pending', async () => {
    api.dependenciesApi.listThreadDependencies.mockResolvedValue({ blocking: [], blocked_by: [] })
    api.threadsApi.list.mockReturnValue(new Promise(() => {}))
    const user = userEvent.setup()
    // SAFETY: test fixture supplies only the fields the component reads
    renderBuilder(<DependencyBuilder thread={thread as never} isOpen onClose={vi.fn()} />)
    await user.type(screen.getByLabelText('Search series to read first'), 'pending')
    await waitFor(() => expect(screen.getByText('Searching…')).toBeInTheDocument())
  })

  it('reports missing issue selections and unmigrated target threads', async () => {
    api.dependenciesApi.listThreadDependencies.mockResolvedValue({ blocking: [], blocked_by: [] })
    api.threadsApi.list.mockResolvedValue({ threads: [{ ...listThread, id: 2, title: 'Prerequisite' }], next_page_token: null, active_count: 0 })
    api.issuesApi.list.mockResolvedValue({
      issues: [{ id: 8, thread_id: 2, issue_number: '1', status: 'unread', read_at: null, created_at: 'now' }],
      total_count: 1,
      page_size: 100,
      next_page_token: null,
    })
    const user = userEvent.setup()
    // SAFETY: test fixture supplies only the fields the component reads
    renderBuilder(<DependencyBuilder thread={thread as never} isOpen onClose={vi.fn()} />)
    await user.type(screen.getByLabelText('Search series to read first'), 'Pre')
    await waitFor(() => expect(screen.getByRole('button', { name: /Prerequisite/ })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: /Prerequisite/ }))
    await waitFor(() => expect(screen.getByLabelText('Issue to read first')).toBeInTheDocument())
    await user.selectOptions(screen.getByLabelText('Issue to read first'), '')
    expect(screen.getByRole('button', { name: /Block issue/ })).toBeDisabled()

    cleanup()
    const unmigratedTarget = { ...thread, total_issues: null }
    // SAFETY: test fixture supplies only the fields the component reads
    renderBuilder(<DependencyBuilder thread={unmigratedTarget as never} isOpen onClose={vi.fn()} />)
    await user.type(screen.getByLabelText('Search series to read first'), 'Pre')
    await waitFor(() => expect(screen.getByRole('button', { name: /Prerequisite/ })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: /Prerequisite/ }))
    await waitFor(() => expect(screen.getByRole('button', { name: /Block issue/ })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: /Block issue/ }))
    expect(screen.getByText('Target series must be migrated to issue tracking before adding issues to read first.')).toBeInTheDocument()
  })

  it('covers note length validation and delete cleanup when the modal closes', async () => {
    const noted = { ...dependency, note: 'Existing' }
    api.dependenciesApi.listThreadDependencies.mockResolvedValue({ blocking: [noted], blocked_by: [] })
    api.dependenciesApi.deleteDependency.mockRejectedValue(new Error('delete failed'))
    const user = userEvent.setup()
    // SAFETY: test fixture supplies only the fields the component reads
    const { rerender } = renderBuilder(<DependencyBuilder thread={thread as never} isOpen onClose={vi.fn()} />)
    await waitFor(() => expect(screen.getByText('Existing')).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: 'Edit note' }))
    const input = screen.getByPlaceholderText('Add a note...')
    fireEvent.change(input, { target: { value: 'x'.repeat(256) } })
    await user.click(screen.getByRole('button', { name: 'Save' }))
    await user.click(screen.getByRole('button', { name: 'Cancel' }))
    fireEvent.click(screen.getByRole('button', { name: 'Remove' }))
    // SAFETY: test fixture provides only the fields the component reads
    rerender(<DependencyBuilder thread={thread as never} isOpen={false} onClose={vi.fn()} />)
    await waitFor(() => expect(api.dependenciesApi.deleteDependency).toHaveBeenCalledWith(4))
  })

  it('commits a pending deletion successfully when the builder closes', async () => {
    const noted = { ...dependency, note: 'Commit on close' }
    api.dependenciesApi.listThreadDependencies.mockResolvedValue({ blocking: [noted], blocked_by: [] })
    api.dependenciesApi.deleteDependency.mockResolvedValue({ message: 'Dependency deleted' })
    const changed = vi.fn()
    const user = userEvent.setup()
    // SAFETY: test fixture supplies only the fields the component reads
    const { rerender } = renderBuilder(<DependencyBuilder thread={thread as never} isOpen onClose={vi.fn()} onChanged={changed} />)
    await waitFor(() => expect(screen.getByText('Commit on close')).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: 'Remove' }))
    // SAFETY: test fixture provides only the fields the component reads
    rerender(<DependencyBuilder thread={thread as never} isOpen={false} onClose={vi.fn()} onChanged={changed} />)
    await waitFor(() => expect(changed).toHaveBeenCalled())
    expect(toast.removeToast).toHaveBeenCalled()
  })

  it('disables duplicate issue dependencies and surfaces API warnings', async () => {
    const issueDependency = { ...dependency, source_issue_id: 8, target_issue_id: 9, source_issue_thread_id: 2, target_issue_thread_id: 1, source_label: 'Prerequisite #1', target_label: 'Target #2', is_issue_level: true }
    api.dependenciesApi.listThreadDependencies.mockResolvedValue({ blocking: [issueDependency], blocked_by: [] })
    api.threadsApi.list.mockResolvedValue({ threads: [{ ...listThread, id: 2, title: 'Prerequisite', total_issues: 3 }], next_page_token: null, active_count: 0 })
    api.issuesApi.list.mockResolvedValue({ issues: [
      { id: 8, thread_id: 2, issue_number: '1', status: 'unread', read_at: null, created_at: 'now' },
      { id: 9, thread_id: 1, issue_number: '2', status: 'unread', read_at: null, created_at: 'now' },
    ], total_count: 2, page_size: 100, next_page_token: null })
    api.dependenciesApi.createDependency.mockResolvedValue({ ...dependency, warning: 'Dependency may create a cycle' })
    const user = userEvent.setup()
    // SAFETY: test fixture supplies only the fields the component reads
    renderBuilder(<DependencyBuilder thread={thread as never} isOpen onClose={vi.fn()} />)
    await user.type(screen.getByLabelText('Search series to read first'), 'Pre')
    await waitFor(() => expect(screen.getByRole('button', { name: /Prerequisite/ })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: /Prerequisite/ }))
    await waitFor(() => expect(screen.getByLabelText('Issue to read first')).toBeInTheDocument())
    await user.selectOptions(screen.getByLabelText('Issue to read first'), '8')
    await user.selectOptions(screen.getByLabelText('Target issue'), '9')
    expect(screen.getByRole('button', { name: 'Already added' })).toBeDisabled()
  })

  it('renders safely when opened without a thread', () => {
    renderBuilder(<DependencyBuilder thread={null} isOpen onClose={vi.fn()} />)
    expect(screen.getByRole('dialog')).toBeInTheDocument()
  })
  it('renders issue-node fallback labels and tolerates a tablist event without focus', async () => {
    const issueDependency = {
      ...dependency,
      source_issue_id: 8,
      target_issue_id: 9,
      source_issue_thread_id: 2,
      target_issue_thread_id: 1,
      source_label: null,
      target_label: null,
      is_issue_level: true,
    }
    api.dependenciesApi.listThreadDependencies.mockResolvedValue({ blocking: [issueDependency], blocked_by: [] })
    api.dependenciesApi.listBlockedThreadIds.mockResolvedValue([1])
    api.threadsApi.list.mockResolvedValue({ threads: [listThread, { ...listThread, id: 2, title: 'Source', total_issues: 3 }], next_page_token: null, active_count: 0 })
    const user = userEvent.setup()
    // SAFETY: test fixture supplies only the fields the component reads
    renderBuilder(<DependencyBuilder thread={thread as never} isOpen onClose={vi.fn()} />)
    await waitFor(() => expect(screen.getByRole('button', { name: /view reading order/i })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: /view reading order/i }))
    fireEvent.keyDown(screen.getByRole('tablist'), { key: 'ArrowRight' })
    await user.click(screen.getByRole('tab', { name: 'Flowchart' }))
    expect(screen.getByTestId('flowchart-container')).toBeInTheDocument()
  })

  it('handles malformed graph dependencies, keyboard tab navigation, empty issues, and blank notes', async () => {
    const malformed = {
      ...dependency,
      id: 5,
      source_thread_id: null,
      target_thread_id: null,
      source_issue_id: 0,
      target_issue_id: 9,
      source_issue_thread_id: null,
      target_issue_thread_id: 1,
      source_label: null,
      target_label: null,
      note: null,
    }
    api.dependenciesApi.listThreadDependencies.mockResolvedValue({ blocking: [malformed], blocked_by: [] })
    api.dependenciesApi.listBlockedThreadIds.mockResolvedValue([])
    api.threadsApi.list.mockResolvedValue({ threads: [listThread, { ...listThread, id: 2, title: 'Prerequisite', total_issues: 3 }], next_page_token: null, active_count: 0 })
    api.issuesApi.list.mockResolvedValue({ issues: [], total_count: 0, page_size: 100, next_page_token: null })
    api.dependenciesApi.updateDependency.mockResolvedValue({ ...malformed, note: null })
    const user = userEvent.setup()
    // SAFETY: test fixture supplies only the fields the component reads
    renderBuilder(<DependencyBuilder thread={thread as never} isOpen onClose={vi.fn()} />)
    await waitFor(() => expect(screen.getByRole('button', { name: /view reading order/i })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: /view reading order/i }))
    const tablist = screen.getByRole('tablist')
    const timeline = screen.getByRole('tab', { name: 'Timeline' })
    const graph = screen.getByRole('tab', { name: 'Flowchart' })
    graph.focus()
    fireEvent.keyDown(tablist, { key: 'ArrowRight' })
    fireEvent.keyDown(tablist, { key: 'ArrowLeft' })
    fireEvent.keyDown(tablist, { key: 'End' })
    expect(graph).toHaveFocus()
    fireEvent.keyDown(tablist, { key: 'Escape' })
    timeline.focus()
    fireEvent.keyDown(tablist, { key: 'ArrowLeft' })
    expect(graph).toHaveFocus()
    await user.click(screen.getByRole('button', { name: '+ Add note' }))
    await user.click(screen.getByRole('button', { name: 'Save' }))
    await waitFor(() => expect(api.dependenciesApi.updateDependency).toHaveBeenCalledWith(5, null))

    await user.type(screen.getByLabelText('Search series to read first'), 'Pre')
    await waitFor(() => expect(screen.getByRole('button', { name: /Prerequisite/ })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: /Prerequisite/ }))
    await waitFor(() => expect(screen.getByLabelText('Issue to read first')).toBeInTheDocument())
    fireEvent.change(screen.getByLabelText('Issue to read first'), { target: { value: '' } })
    fireEvent.change(screen.getByLabelText('Target issue'), { target: { value: '' } })
    expect(screen.getAllByText('No unread issues available')).toHaveLength(2)
  })
})
