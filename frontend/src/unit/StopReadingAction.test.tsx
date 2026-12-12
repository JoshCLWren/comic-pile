import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import StopReadingAction from '../components/StopReadingAction'
import { ComicIssueCard } from '../components/ComicIssueCard'
import type { ReadingAbandonmentPreview } from '../services/api-reading-abandonments'

const mocks = vi.hoisted(() => ({
  preview: vi.fn(),
  commit: vi.fn(),
  restore: vi.fn(),
  invalidateAfterStopReading: vi.fn(),
}))

vi.mock('../services/api-reading-abandonments', () => ({
  readingAbandonmentsApi: {
    preview: mocks.preview,
    commit: mocks.commit,
    restore: mocks.restore,
  },
}))

vi.mock('../query/cacheEffects', () => ({
  invalidateAfterStopReading: (...args: unknown[]) => mocks.invalidateAfterStopReading(...args),
}))

function bpPreview(overrides: Partial<ReadingAbandonmentPreview> = {}): ReadingAbandonmentPreview {
  return {
    mode: 'series',
    scope_hash: 'hash-bp',
    already_excluded: false,
    nothing_to_stop: false,
    series_count: 1,
    unread_issue_count: 12,
    protected_series_count: 0,
    series: [
      {
        thread_id: 3186,
        title: 'Ultimate Black Panther',
        scope: 'series',
        unread_issue_count: 12,
        protected: false,
        shared_list_names: [],
      },
    ],
    affected_lists: [{ id: 1000008, name: 'Ultimate Universe', is_source: true, shared_issue_count: 0 }],
    ...overrides,
  }
}

function authorityPreview(includeProtected: boolean): ReadingAbandonmentPreview {
  return {
    mode: 'whole_list',
    scope_hash: includeProtected ? 'hash-auth-all' : 'hash-auth-protected',
    already_excluded: false,
    nothing_to_stop: false,
    series_count: 18,
    unread_issue_count: 147,
    protected_series_count: includeProtected ? 0 : 2,
    series: [],
    affected_lists: [
      { id: 1000018, name: 'The Authority', is_source: true, shared_issue_count: 0 },
      { id: 77, name: 'Elsewhere', is_source: false, shared_issue_count: 3 },
    ],
  }
}

function renderSeries() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return render(
    <QueryClientProvider client={client}>
      <StopReadingAction intent="series" threadId={3186} title="Ultimate Black Panther" />
    </QueryClientProvider>,
  )
}

function renderWholeList() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return render(
    <QueryClientProvider client={client}>
      <StopReadingAction intent="whole_list" listId={1000018} listName="The Authority" />
    </QueryClientProvider>,
  )
}

beforeEach(() => {
  vi.clearAllMocks()
  mocks.preview.mockResolvedValue(bpPreview())
  mocks.commit.mockResolvedValue({
    operation_id: 42,
    already_excluded: false,
    series_count: 1,
    unread_issue_count: 12,
    excluded_thread_ids: [3186],
    protected_series_count: 0,
  })
  mocks.restore.mockResolvedValue({ operation_id: 42, restored_thread_ids: [3186], restored_issue_ids: [] })
  mocks.invalidateAfterStopReading.mockResolvedValue(undefined)
})

describe('StopReadingAction (series)', () => {
  it('summarizes the server preview compactly and commits exactly once', async () => {
    let resolveCommit!: (value: unknown) => void
    mocks.commit.mockImplementationOnce(() => new Promise((resolve) => { resolveCommit = resolve }))
    const user = userEvent.setup()
    renderSeries()

    await user.click(screen.getByRole('button', { name: 'Stop reading Ultimate Black Panther' }))
    const dialog = await screen.findByTestId('stop-reading-dialog')
    expect(await within(dialog).findByText(/12 unread issues will stop/)).toBeInTheDocument()
    expect(within(dialog).getByText(/Other series and their order stay as they are/)).toBeInTheDocument()
    expect(within(dialog).getByText(/Nothing is marked read/)).toBeInTheDocument()
    // No per-issue dependency dump or scrollable issue list in our content:
    // the shared Modal body owns viewport-bounded scrolling, but the
    // confirmation itself is one compact summary with both actions.
    expect(within(dialog).queryAllByRole('listitem')).toHaveLength(0)
    expect(within(dialog).getByTestId('stop-reading-content').className).not.toContain('overflow-y-auto')
    expect(within(dialog).getByRole('button', { name: 'Cancel' })).toBeInTheDocument()

    const confirm = within(dialog).getByTestId('confirm-stop-reading')
    await user.click(confirm)
    await user.click(confirm)
    await waitFor(() => expect(mocks.commit).toHaveBeenCalledTimes(1))
    expect(mocks.commit).toHaveBeenCalledWith(expect.objectContaining({
      mode: 'series',
      thread_id: 3186,
      scope_hash: 'hash-bp',
    }))

    resolveCommit({
      operation_id: 42, already_excluded: false, series_count: 1,
      unread_issue_count: 12, excluded_thread_ids: [3186], protected_series_count: 0,
    })
    expect(await screen.findByText(/Stopped reading Ultimate Black Panther/)).toBeInTheDocument()
    await waitFor(() => expect(mocks.invalidateAfterStopReading).toHaveBeenCalled())

    await user.click(screen.getByRole('button', { name: 'Restore' }))
    await waitFor(() => expect(mocks.restore).toHaveBeenCalledWith(42))
    expect(await screen.findByText(/Restored\. The stopped series are back/)).toBeInTheDocument()
  })

  it('sends nothing on cancel', async () => {
    const user = userEvent.setup()
    renderSeries()
    await user.click(screen.getByRole('button', { name: 'Stop reading Ultimate Black Panther' }))
    const dialog = await screen.findByTestId('stop-reading-dialog')
    await user.click(await within(dialog).findByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(screen.queryByTestId('stop-reading-dialog')).not.toBeInTheDocument())
    expect(mocks.commit).not.toHaveBeenCalled()
  })

  it('shows the already-stopped state without a confirm action', async () => {
    mocks.preview.mockResolvedValue(bpPreview({ nothing_to_stop: true, already_excluded: true, unread_issue_count: 0 }))
    const user = userEvent.setup()
    renderSeries()
    await user.click(screen.getByRole('button', { name: 'Stop reading Ultimate Black Panther' }))
    const dialog = await screen.findByTestId('stop-reading-dialog')
    expect(await within(dialog).findByText(/Already stopped/)).toBeInTheDocument()
    expect(within(dialog).queryByTestId('confirm-stop-reading')).not.toBeInTheDocument()
  })

  it('keeps the dialog and choices on failure, then retries once', async () => {
    mocks.commit
      .mockRejectedValueOnce({ response: { data: { detail: 'Scope changed since preview' } } })
      .mockResolvedValueOnce({
        operation_id: 43, already_excluded: false, series_count: 1,
        unread_issue_count: 12, excluded_thread_ids: [3186], protected_series_count: 0,
      })
    const user = userEvent.setup()
    renderSeries()
    await user.click(screen.getByRole('button', { name: 'Stop reading Ultimate Black Panther' }))
    const dialog = await screen.findByTestId('stop-reading-dialog')
    await user.click(await within(dialog).findByTestId('confirm-stop-reading'))
    expect(await within(dialog).findByRole('alert')).toHaveTextContent(/Scope changed/)
    await user.click(within(dialog).getByTestId('confirm-stop-reading'))
    await waitFor(() => expect(mocks.commit).toHaveBeenCalledTimes(2))
    expect(await screen.findByText(/Stopped reading Ultimate Black Panther/)).toBeInTheDocument()
  })
})

describe('StopReadingAction (whole list / branch)', () => {
  it('summarizes Authority-scale abandonment from the preview counts', async () => {
    mocks.preview.mockImplementation(async (req: { include_protected_series?: boolean }) =>
      authorityPreview(req.include_protected_series === true))
    const user = userEvent.setup()
    renderWholeList()

    await user.click(screen.getByRole('button', { name: 'Abandon remaining list' }))
    const dialog = await screen.findByTestId('stop-reading-dialog')
    expect(await within(dialog).findByText(/18 series · 147 unread issues will stop/)).toBeInTheDocument()
    expect(within(dialog).getByText(/also in another active list \(Elsewhere\)/)).toBeInTheDocument()

    await user.click(within(dialog).getByLabelText(/Stop shared series everywhere too/))
    await waitFor(() => expect(mocks.preview).toHaveBeenCalledWith(expect.objectContaining({
      mode: 'whole_list', list_id: 1000018, include_protected_series: true,
    })))
    await waitFor(() => expect(within(dialog).getByTestId('confirm-stop-reading')).toBeEnabled())

    mocks.commit.mockResolvedValueOnce({
      operation_id: 44, already_excluded: false, series_count: 18,
      unread_issue_count: 147, excluded_thread_ids: [], protected_series_count: 0,
    })
    await user.click(within(dialog).getByTestId('confirm-stop-reading'))
    await waitFor(() => expect(mocks.commit).toHaveBeenCalledWith(expect.objectContaining({
      mode: 'whole_list', list_id: 1000018, include_protected_series: true, scope_hash: 'hash-auth-all',
    })))
  })

  it('preserves the shared-choice on commit failure', async () => {
    mocks.preview.mockImplementation(async (req: { include_protected_series?: boolean }) =>
      authorityPreview(req.include_protected_series === true))
    mocks.commit.mockRejectedValueOnce({ response: { data: { detail: 'Boom' } } })
    const user = userEvent.setup()
    renderWholeList()
    await user.click(screen.getByRole('button', { name: 'Abandon remaining list' }))
    const dialog = await screen.findByTestId('stop-reading-dialog')
    const everywhere = await within(dialog).findByLabelText(/Stop shared series everywhere too/)
    await user.click(everywhere)
    await waitFor(() => expect(within(dialog).getByTestId('confirm-stop-reading')).toBeEnabled())
    await user.click(within(dialog).getByTestId('confirm-stop-reading'))
    expect(await within(dialog).findByRole('alert')).toHaveTextContent(/Boom/)
    expect(screen.getByLabelText(/Stop shared series everywhere too/)).toBeChecked()
  })

  it('branch abandonment targets the exact anchor issue', async () => {
    mocks.preview.mockResolvedValue(bpPreview({
      mode: 'branch', scope_hash: 'hash-branch', series_count: 3, unread_issue_count: 9,
    }))
    const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
    const user = userEvent.setup()
    render(
      <QueryClientProvider client={client}>
        <StopReadingAction
          intent="branch"
          listId={1000008}
          listName="Ultimate Universe"
          anchorIssueId={6013}
          anchorLabel="Ultimate Black Panther #13"
        />
      </QueryClientProvider>,
    )
    await user.click(screen.getByRole('button', { name: 'Abandon downstream branch' }))
    const dialog = await screen.findByTestId('stop-reading-dialog')
    expect(await within(dialog).findByText(/from Ultimate Black Panther #13 onward/)).toBeInTheDocument()
    await user.click(within(dialog).getByTestId('confirm-stop-reading'))
    await waitFor(() => expect(mocks.commit).toHaveBeenCalledWith(expect.objectContaining({
      mode: 'branch', list_id: 1000008, anchor_issue_id: 6013, scope_hash: 'hash-branch',
    })))
  })
})

describe('StopReadingAction on the shared issue card', () => {
  it('exposes Stop reading for the exact series on owned cards only', () => {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
    const card = {
      issue_id: 75, thread_id: 8, thread_title: 'Cable', issue_number: 'Annual 1',
      status: 'unread' as const, rating: null, mapping_state: 'unmapped', has_confirmed_identity: false,
    }
    const { unmount } = render(
      <QueryClientProvider client={client}>
        <ComicIssueCard issueId={75} card={card} threadTitle="Cable" issueNumber="Annual 1" status="unread" showMapping={false} />
      </QueryClientProvider>,
    )
    expect(screen.getByRole('button', { name: 'Stop reading Cable' })).toBeInTheDocument()
    unmount()
    render(
      <QueryClientProvider client={client}>
        <ComicIssueCard issueId={75} card={card} threadTitle="Cable" issueNumber="Annual 1" status="unread" showMapping={false} isOwned={false} />
      </QueryClientProvider>,
    )
    expect(screen.queryByRole('button', { name: 'Stop reading Cable' })).not.toBeInTheDocument()
  })
})
