import { fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { issueCardsApi } from '../services/issueCardsApi'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import IssueCorrectionDialog, {
  type IssueCorrectionIssuesApi,
} from '../components/IssueCorrectionDialog'
import { bulkReadReceiptKey, writeBulkReadReceipt } from '../hooks/useBulkReadOperations'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import type { Issue, IssueListResponse } from '../types'

// Injectable fakes passed through the real component props — no module mocking of the API.
const list = vi.fn<IssueCorrectionIssuesApi['list']>()
const create = vi.fn<IssueCorrectionIssuesApi['create']>()
const markRead = vi.fn<IssueCorrectionIssuesApi['markRead']>()
const markUnread = vi.fn<IssueCorrectionIssuesApi['markUnread']>()
const bulkMarkRead = vi.fn<IssueCorrectionIssuesApi['bulkMarkRead']>()
const bulkMarkUnread = vi.fn<IssueCorrectionIssuesApi['bulkMarkUnread']>()
const move = vi.fn<IssueCorrectionIssuesApi['move']>()
const issuesApi: IssueCorrectionIssuesApi = {
  list,
  create,
  markRead,
  markUnread,
  bulkMarkRead,
  bulkMarkUnread,
  move,
}

const issue = (overrides: Partial<Issue> & Pick<Issue, 'id' | 'issue_number'>): Issue => ({
  thread_id: 42,
  status: 'unread',
  read_at: null,
  created_at: '2026-04-17T00:00:00Z',
  ...overrides,
})

const listResponse = (issues: Issue[]): IssueListResponse => ({
  issues,
  total_count: issues.length,
  page_size: 100,
  next_page_token: null,
})

const renderDialog = (props: Partial<Parameters<typeof IssueCorrectionDialog>[0]> = {}) => {
  const onClose = vi.fn()
  const onSuccess = vi.fn()

  render(
    <IssueCorrectionDialog
      isOpen
      threadId={42}
      currentIssueNumber="1"
      totalIssues={3}
      threadTitle="Test Comic"
      onClose={onClose}
      onSuccess={onSuccess}
      issuesApi={issuesApi}
      dependenciesApi={{ listForThread: vi.fn().mockResolvedValue({ issues: [] }) }}
      {...props}
    />
  )

  return { onClose, onSuccess }
}

describe('IssueCorrectionDialog', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    window.localStorage.clear()
    markRead.mockResolvedValue(undefined)
    markUnread.mockResolvedValue(undefined)
    bulkMarkRead.mockResolvedValue({ id: 1, operation_type: 'bulk_mark_read', created_at: '', items: [] })
    bulkMarkUnread.mockResolvedValue({ id: 2, operation_type: 'bulk_mark_unread', created_at: '', items: [] })
    move.mockResolvedValue(undefined)
  })

  it('accepts an existing non-numeric issue identifier', async () => {
    const issues = [
      issue({ id: 1, issue_number: '1' }),
      issue({ id: 2, issue_number: 'Annual 1', status: 'read' }),
      issue({ id: 3, issue_number: '2' }),
    ]
    list
      .mockResolvedValueOnce(listResponse(issues))
      .mockResolvedValueOnce(listResponse(issues))
      .mockResolvedValueOnce(listResponse(issues))

    const { onClose, onSuccess } = renderDialog()

    const input = await screen.findByLabelText(/what issue are you currently on/i)
    await userEvent.clear(input)
    await userEvent.type(input, 'Annual 1')
    await userEvent.click(screen.getByRole('button', { name: 'Review changes' }))
    await screen.findByTestId('bulk-read-preview')
    await userEvent.click(screen.getByRole('button', { name: 'Confirm bulk read' }))

    await waitFor(() => {
      expect(bulkMarkRead).toHaveBeenCalledWith([1])
    })
    expect(markUnread).toHaveBeenCalledWith(2)
    expect(create).not.toHaveBeenCalled()
    expect(onSuccess).toHaveBeenCalledOnce()
    await screen.findByTestId('bulk-read-review')
    await userEvent.click(screen.getByRole('button', { name: 'Done' }))
    expect(onClose).toHaveBeenCalledOnce()
  })

  it('creates a missing text issue at the selected position', async () => {
    const initialIssues = [
      issue({ id: 1, issue_number: '1', status: 'read' }),
      issue({ id: 2, issue_number: '2' }),
    ]
    const createdIssue = issue({ id: 3, issue_number: 'Annual 1' })

    // The stale-review check runs against pre-mutation state, so every load
    // before confirmation still sees the original list.
    list.mockResolvedValue(listResponse(initialIssues))
    create.mockResolvedValueOnce(listResponse([createdIssue]))

    const { onSuccess } = renderDialog()

    const input = await screen.findByLabelText(/what issue are you currently on/i)
    await userEvent.clear(input)
    await userEvent.type(input, 'Annual 1')
    await userEvent.selectOptions(screen.getByLabelText(/place new issue/i), '1')
    await userEvent.click(screen.getByRole('button', { name: 'Review changes' }))
    await screen.findByTestId('bulk-read-preview')
    await userEvent.click(screen.getByRole('button', { name: 'Confirm bulk read' }))

    await waitFor(() => {
      expect(create).toHaveBeenCalledWith(42, 'Annual 1', {
        insert_after_issue_id: 1,
      })
    })
    expect(move).not.toHaveBeenCalled()
    expect(onSuccess).toHaveBeenCalledOnce()
  })

  it('rejects a confirmation when the reviewed issue set changed since preview', async () => {
    const reviewed = [issue({ id: 1, issue_number: '1' }), issue({ id: 2, issue_number: '2', status: 'read' })]
    const changed = [issue({ id: 1, issue_number: '1', status: 'read' }), issue({ id: 2, issue_number: '2', status: 'read' })]
    list
      .mockResolvedValueOnce(listResponse(reviewed))
      .mockResolvedValueOnce(listResponse(reviewed))
      .mockResolvedValueOnce(listResponse(changed))

    renderDialog()
    const input = await screen.findByLabelText(/what issue are you currently on/i)
    await userEvent.clear(input)
    await userEvent.type(input, '2')
    await userEvent.click(screen.getByRole('button', { name: 'Review changes' }))
    await screen.findByTestId('bulk-read-preview')
    await userEvent.click(screen.getByRole('button', { name: 'Confirm bulk read' }))

    expect(await screen.findByText(/issues changed since review/i)).toBeInTheDocument()
    expect(bulkMarkRead).not.toHaveBeenCalled()
  })

  it('rejects a stale review before creating a new issue', async () => {
    // The reviewed set was correct, but an issue changed before confirmation.
    // No create, move, or bulk write may happen after a stale review (#4655 F3).
    const reviewed = [issue({ id: 1, issue_number: '1' }), issue({ id: 2, issue_number: '2' })]
    const changed = [issue({ id: 1, issue_number: '1', status: 'read' }), issue({ id: 2, issue_number: '2' })]
    list
      .mockResolvedValueOnce(listResponse(reviewed))
      .mockResolvedValueOnce(listResponse(reviewed))
      .mockResolvedValueOnce(listResponse(changed))

    renderDialog()
    const input = await screen.findByLabelText(/what issue are you currently on/i)
    await userEvent.clear(input)
    await userEvent.type(input, 'Annual 1')
    await userEvent.click(screen.getByRole('button', { name: 'Review changes' }))
    await screen.findByTestId('bulk-read-preview')
    await userEvent.click(screen.getByRole('button', { name: 'Confirm bulk read' }))

    expect(await screen.findByText(/issues changed since review/i)).toBeInTheDocument()
    expect(create).not.toHaveBeenCalled()
    expect(move).not.toHaveBeenCalled()
    expect(bulkMarkRead).not.toHaveBeenCalled()
  })

  it('binds confirmation to the reviewed version when ids alone are unchanged', async () => {
    const reviewed = [
      issue({ id: 1, issue_number: '1' }),
      issue({ id: 2, issue_number: '2', status: 'read' }),
    ]
    const changed = [
      issue({ id: 1, issue_number: '1' }),
      issue({ id: 2, issue_number: '2', status: 'unread' }),
    ]
    list
      .mockResolvedValueOnce(listResponse(reviewed))
      .mockResolvedValueOnce(listResponse(reviewed))
      .mockResolvedValueOnce(listResponse(changed))

    renderDialog()
    const input = await screen.findByLabelText(/what issue are you currently on/i)
    await userEvent.clear(input)
    await userEvent.type(input, '2')
    await userEvent.click(screen.getByRole('button', { name: 'Review changes' }))
    await screen.findByTestId('bulk-read-preview')
    await userEvent.click(screen.getByRole('button', { name: 'Confirm bulk read' }))

    expect(await screen.findByText(/issues changed since review/i)).toBeInTheDocument()
    expect(bulkMarkRead).not.toHaveBeenCalled()
    expect(markUnread).not.toHaveBeenCalled()
  })

  it('retries failed loads and reports update failures', async () => {
    list.mockRejectedValue(new Error('load failed'))
    const { onClose } = renderDialog({ currentIssueNumber: null })
    await waitFor(() => expect(screen.getByText(/multiple attempts/i)).toBeInTheDocument())
    await userEvent.click(screen.getByRole('button', { name: 'Retry' }))
    expect(list).toHaveBeenCalled()
    await userEvent.click(screen.getByRole('button', { name: 'Close modal' }))
    expect(onClose).toHaveBeenCalled()
  })

  it('inserts a numeric issue at the beginning and handles missing API results', async () => {
    const existing = [issue({ id: 1, issue_number: '1', status: 'read' })]
    list.mockResolvedValue(listResponse(existing))
    create.mockResolvedValueOnce(listResponse([]))
    const { onSuccess } = renderDialog()
    const input = await screen.findByLabelText(/what issue are you currently on/i)
    await userEvent.clear(input)
    await userEvent.type(input, '2')
    await userEvent.selectOptions(screen.getByLabelText(/place new issue/i), 'start')
    await userEvent.click(screen.getByRole('button', { name: 'Review changes' }))
    await screen.findByTestId('bulk-read-preview')
    await userEvent.click(screen.getByRole('button', { name: 'Confirm bulk read' }))
    await waitFor(() => expect(screen.getByText(/failed to update issue/i)).toBeInTheDocument())
    expect(onSuccess).not.toHaveBeenCalled()
  })

  it('moves a newly created issue to the beginning without bulk-reading later issues', async () => {
    // The projected insertion order is authoritative for both preview and
    // confirmation (#4655 review R3): inserting at the start leaves no issue
    // before the target, so there is nothing to bulk read.
    const existing = [issue({ id: 1, issue_number: '1', status: 'unread' })]
    const created = issue({ id: 2, issue_number: '2', status: 'unread' })
    list.mockResolvedValue(listResponse(existing))
    create.mockResolvedValueOnce(listResponse([created]))

    const { onSuccess } = renderDialog()
    const input = await screen.findByLabelText(/what issue are you currently on/i)
    await userEvent.clear(input)
    await userEvent.type(input, '2')
    await userEvent.selectOptions(screen.getByLabelText(/place new issue/i), 'start')
    await userEvent.click(screen.getByRole('button', { name: 'Review changes' }))
    await screen.findByTestId('bulk-read-preview')
    await userEvent.click(screen.getByRole('button', { name: 'Confirm bulk read' }))

    await waitFor(() => expect(create).toHaveBeenCalledWith(42, '2', { insert_after_issue_id: null }))
    await waitFor(() => expect(move).toHaveBeenCalledWith(2, null))
    await waitFor(() => expect(onSuccess).toHaveBeenCalledOnce())
    expect(bulkMarkRead).not.toHaveBeenCalled()
  })

  it('supports the numeric stepper boundaries and rejects blank submissions', async () => {
    list.mockResolvedValue(listResponse([issue({ id: 1, issue_number: '1' })]))
    renderDialog({ currentIssueNumber: null, totalIssues: 1 })
    const input = await screen.findByLabelText(/what issue are you currently on/i)
    await userEvent.clear(input)
    await userEvent.click(screen.getByRole('button', { name: 'Review changes' }))
    expect(screen.getByText(/please enter an issue identifier/i)).toBeInTheDocument()

    await userEvent.type(input, '1')
    await userEvent.click(screen.getByRole('button', { name: 'Increase issue number' }))
    expect(input).toHaveValue('1')
    await userEvent.click(screen.getByRole('button', { name: 'Decrease issue number' }))
    expect(input).toHaveValue('1')
  })

  it('paginates issue loading and leaves annual identifiers to text entry', async () => {
    list
      .mockResolvedValueOnce({ ...listResponse([issue({ id: 1, issue_number: '1' })]), next_page_token: 'next' })
      .mockResolvedValueOnce(listResponse([issue({ id: 2, issue_number: 'Annual 1' })]))
    renderDialog({ currentIssueNumber: null, totalIssues: null })
    await screen.findByLabelText(/what issue are you currently on/i)
    expect(list).toHaveBeenCalledTimes(2)
    const input = screen.getByLabelText(/what issue are you currently on/i)
    await userEvent.clear(input)
    await userEvent.type(input, 'Annual 1')
    await userEvent.click(screen.getByRole('button', { name: 'Increase issue number' }))
    expect(input).toHaveValue('Annual 1')
  })

  it('reports a missing target after a successful create and stops propagation inside the dialog', async () => {
    const existing = [issue({ id: 1, issue_number: '1' })]
    list.mockResolvedValue(listResponse(existing))
    create.mockResolvedValue(listResponse([issue({ id: 2, issue_number: 'Other' })]))
    const { onClose } = renderDialog()
    const input = await screen.findByLabelText(/what issue are you currently on/i)
    await userEvent.clear(input)
    await userEvent.type(input, 'Missing')
    await userEvent.click(screen.getByRole('button', { name: 'Review changes' }))
    await screen.findByTestId('bulk-read-preview')
    await userEvent.click(screen.getByRole('button', { name: 'Confirm bulk read' }))
    await waitFor(() => expect(screen.getByText(/failed to update issue/i)).toBeInTheDocument())
    fireEvent.click(screen.getByText('Fix Issue Number'))
    expect(onClose).not.toHaveBeenCalled()
  })
  it('refuses to guess which owned issue is selected when issue numbers are duplicated', async () => {
    list.mockResolvedValue(listResponse([
      issue({ id: 10, issue_number: '1', status: 'unread' }),
      issue({ id: 11, issue_number: '1', status: 'read' }),
    ]))
    renderDialog()
    await screen.findByLabelText(/what issue are you currently on/i)
    expect(screen.queryByTestId('issue-card-trigger-10')).not.toBeInTheDocument()
    expect(screen.queryByTestId('issue-card-trigger-11')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Review changes' })).toBeEnabled()
  })

  it('keeps an exact issue direct read independent of the correction form and refreshes on commit', async () => {
    const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards')
    const patchIssue = vi.spyOn(issueCardsApi, 'patchIssue')
    fetchCards.mockResolvedValue([{
      issue_id: 10, thread_id: 42, thread_title: 'Test Comic', issue_number: 'Annual 1',
      status: 'unread', rating: null, mapping_state: 'unmapped',
      has_confirmed_identity: false,
    }])
    patchIssue.mockResolvedValue({
      issue: {
        issue_id: 10, thread_id: 42, thread_title: 'Test Comic', issue_number: 'Annual 1',
        status: 'read', rating: 3.5, mapping_state: 'unmapped',
        has_confirmed_identity: false,
      },
      thread: { thread_id: 42, issues_remaining: 1, status: 'active' },
      read_event_created: true, rating_event_created: true, replayed: false,
    })
    list.mockResolvedValue(listResponse([issue({ id: 10, issue_number: 'Annual 1' })]))
    const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
    const onSuccess = vi.fn()
    const onClose = vi.fn()
    render(
      <QueryClientProvider client={client}>
        <IssueCorrectionDialog
          isOpen threadId={42} currentIssueNumber="Annual 1" totalIssues={1}
          threadTitle="Test Comic" onSuccess={onSuccess} onClose={onClose} issuesApi={issuesApi}
        />
      </QueryClientProvider>,
    )
    const action = await screen.findByRole('button', { name: 'Reading and ComicVine match actions for Test Comic #Annual 1' })
    expect(fetchCards).not.toHaveBeenCalled()
    await userEvent.click(action)
    await screen.findByRole('button', { name: 'Read now' })
    await userEvent.click(screen.getByRole('button', { name: 'Read now' }))
    fireEvent.change(screen.getByRole('slider'), { target: { value: '3.5' } })
    await userEvent.click(screen.getByRole('button', { name: 'Mark read & save' }))
    await waitFor(() => expect(patchIssue).toHaveBeenCalledWith(10, expect.objectContaining({ status: 'read', rating: 3.5 })))
    await waitFor(() => expect(onSuccess).toHaveBeenCalledOnce())
    expect(onClose).not.toHaveBeenCalled()
    expect(create).not.toHaveBeenCalled()
    expect(list).toHaveBeenCalledTimes(2)
    fetchCards.mockRestore()
    patchIssue.mockRestore()
  })

  it('previews and confirms a new issue appended at the end', async () => {
    const existing = [issue({ id: 1, issue_number: '1' }), issue({ id: 2, issue_number: '2' })]
    const created = issue({ id: 3, issue_number: 'Annual 1' })
    list.mockResolvedValue(listResponse(existing))
    create.mockResolvedValueOnce(listResponse([created]))

    renderDialog()
    const input = await screen.findByLabelText(/what issue are you currently on/i)
    await userEvent.clear(input)
    await userEvent.type(input, 'Annual 1')
    await userEvent.click(screen.getByRole('button', { name: 'Review changes' }))

    expect(await screen.findByTestId('bulk-read-preview')).toHaveTextContent('Marking 2 issues')
    await userEvent.click(screen.getByRole('button', { name: 'Confirm bulk read' }))

    await waitFor(() => expect(create).toHaveBeenCalledWith(42, 'Annual 1', { insert_after_issue_id: null }))
    await waitFor(() => expect(bulkMarkRead).toHaveBeenCalledWith([1, 2]))
  })

  it('projects an end insertion when the selected anchor is no longer present', async () => {
    const existing = [issue({ id: 1, issue_number: '1' }), issue({ id: 2, issue_number: '2' })]
    const created = issue({ id: 3, issue_number: 'Annual 1' })
    list.mockResolvedValue(listResponse(existing))
    create.mockResolvedValueOnce(listResponse([created]))

    renderDialog()
    const input = await screen.findByLabelText(/what issue are you currently on/i)
    await userEvent.clear(input)
    await userEvent.type(input, 'Annual 1')
    fireEvent.change(screen.getByLabelText(/place new issue/i), { target: { value: '999' } })
    await userEvent.click(screen.getByRole('button', { name: 'Review changes' }))

    expect(await screen.findByTestId('bulk-read-preview')).toHaveTextContent('Marking 2 issues')
    await userEvent.click(screen.getByRole('button', { name: 'Confirm bulk read' }))

    // A stale/missing anchor is projected to the end in the preview AND in the
    // create request; the reviewed affected set is what gets written (#4655 F2).
    await waitFor(() => expect(create).toHaveBeenCalledWith(42, 'Annual 1', { insert_after_issue_id: null }))
    await waitFor(() => expect(bulkMarkRead).toHaveBeenCalledWith([1, 2]))
  })

  it('previews ratings, the dependent frontier and the projected final state', async () => {
    list.mockResolvedValue(listResponse([
      issue({ id: 1, issue_number: '1', status: 'read' }),
      issue({ id: 2, issue_number: '2', status: 'unread' }),
      issue({ id: 3, issue_number: '3', status: 'unread' }),
    ]))
    const cardsApi = {
      fetchCards: vi.fn().mockResolvedValue([
        { issue_id: 2, rating: 4.5 },
        { issue_id: 3, rating: null },
      ]),
    }
    const dependenciesApi = {
      listForThread: vi.fn().mockResolvedValue({
        issues: [
          // Outgoing edge fields describe the dependent target on the real wire.
          {
            issue_id: 2,
            incoming: [],
            outgoing: [{
              source_issue_id: 4,
              source_issue_number: '4',
              source_thread_title: 'Test Comic',
            }],
          },
          { issue_id: 3, incoming: [], outgoing: [] },
        ],
      }),
    }

    // The target (#6) is created but deliberately left unread, so the series
    // cannot be reported as completed even though every older issue is read.
    renderDialog({ cardsApi, dependenciesApi })
    const input = await screen.findByLabelText(/what issue are you currently on/i)
    await userEvent.clear(input)
    await userEvent.type(input, '6')
    await userEvent.click(screen.getByRole('button', { name: 'Review changes' }))

    const preview = await screen.findByTestId('bulk-read-preview')
    expect(preview).toHaveTextContent('Marking 2 issues as read before #6.')
    expect(preview).toHaveTextContent('rated 4.5')
    expect(preview).toHaveTextContent('no rating')
    expect(preview).toHaveTextContent('Issues that depend on these: Test Comic #4')
    expect(preview).toHaveTextContent('Series completion effect: series will remain active.')
    expect(preview).toHaveTextContent('Read states explained')
  })

  it('previews a dependent issue in another series from the real outgoing-edge shape', async () => {
    list.mockResolvedValue(listResponse([
      issue({ id: 1, issue_number: '1', status: 'read' }),
      issue({ id: 2, issue_number: '2', status: 'read' }),
      issue({ id: 3, issue_number: '3', status: 'read' }),
      issue({ id: 4, issue_number: '4' }),
      issue({ id: 5, issue_number: '5' }),
    ]))
    const dependenciesApi = {
      listForThread: vi.fn().mockResolvedValue({
        issues: [
          { issue_id: 4, incoming: [], outgoing: [] },
          {
            issue_id: 5,
            incoming: [],
            outgoing: [{
              source_issue_id: 900,
              source_issue_number: '1',
              source_thread_title: 'Dependent Series',
            }],
          },
        ],
      }),
    }

    renderDialog({ dependenciesApi })
    const input = await screen.findByLabelText(/what issue are you currently on/i)
    await userEvent.clear(input)
    await userEvent.type(input, '6')
    await userEvent.click(screen.getByRole('button', { name: 'Review changes' }))

    const preview = await screen.findByTestId('bulk-read-preview')
    expect(preview).toHaveTextContent('Marking 2 issues as read before #6.')
    expect(preview).toHaveTextContent('Issues that depend on these: Dependent Series #1')
    expect(preview).not.toHaveTextContent('no direct dependent issues detected')
  })

  it('keeps a best-effort preview when dependency data is absent', async () => {
    list.mockResolvedValue(listResponse([issue({ id: 2, issue_number: '2' })]))
    const dependenciesApi = { listForThread: vi.fn().mockResolvedValue({}) }
    renderDialog({ dependenciesApi })
    const input = await screen.findByLabelText(/what issue are you currently on/i)
    await userEvent.clear(input)
    await userEvent.type(input, '2')
    await userEvent.click(screen.getByRole('button', { name: 'Review changes' }))

    expect(await screen.findByTestId('bulk-read-preview')).toHaveTextContent(
      'no direct dependent issues detected in this series.',
    )
  })

  it('returns from the preview to the form before any write', async () => {
    list.mockResolvedValue(listResponse([issue({ id: 1, issue_number: '1' })]))
    renderDialog()
    const input = await screen.findByLabelText(/what issue are you currently on/i)
    await userEvent.clear(input)
    await userEvent.type(input, '1')
    await userEvent.click(screen.getByRole('button', { name: 'Review changes' }))
    await screen.findByTestId('bulk-read-preview')

    await userEvent.click(screen.getByRole('button', { name: 'Back' }))
    expect(screen.queryByTestId('bulk-read-preview')).not.toBeInTheDocument()
    expect(bulkMarkRead).not.toHaveBeenCalled()
  })

  it('keeps the undo receipt when a discovery read fails with a retryable error', async () => {
    writeBulkReadReceipt(42, 78)
    const getReadOperation = vi.fn().mockRejectedValue({ response: { status: 503 } })
    list.mockResolvedValue(listResponse([issue({ id: 2, issue_number: '2' })]))
    renderDialog({ issuesApi: { ...issuesApi, getReadOperation } })

    expect(await screen.findByText(/its undo receipt was kept for retry/i)).toBeInTheDocument()
    expect(window.localStorage.getItem(bulkReadReceiptKey(42, 78))).toBe('1')
  })

  it('undoes the exact persisted operation and reports partial skips', async () => {
    writeBulkReadReceipt(42, 77)
    const getReadOperation = vi.fn().mockResolvedValue({
      id: 77,
      operation_type: 'bulk_mark_read',
      created_at: '2026-01-02T03:04:05Z',
      items: [{ issue_id: 2, thread_id: 42, issue_number: '2', previous_status: 'unread' }],
    })
    const undoReadOperation = vi.fn().mockResolvedValue({ skipped_issue_ids: [99] })
    list.mockResolvedValue(listResponse([issue({ id: 2, issue_number: '2' })]))
    // #5694: an undo must reconcile reader-owned stats without a hard reload.
    const invalidate = vi.spyOn(queryClient, 'invalidateQueries').mockResolvedValue()
    const { onClose } = renderDialog({
      issuesApi: { ...issuesApi, getReadOperation, undoReadOperation },
    })

    expect(await screen.findByTestId('bulk-read-review')).toHaveTextContent('Operation #77 recorded 1 issue changes')
    await userEvent.click(screen.getByRole('button', { name: 'Undo' }))

    await waitFor(() => expect(undoReadOperation).toHaveBeenCalledWith(77))
    expect(await screen.findByText(/undo skipped 1 issue\(s\) changed later/i)).toBeInTheDocument()
    expect(window.localStorage.getItem(bulkReadReceiptKey(42, 77))).toBeNull()
    expect(invalidate).toHaveBeenCalledWith({ queryKey: queryKeys.readerStats.all })
    expect(onClose).toHaveBeenCalledOnce()
    invalidate.mockRestore()
  })

  it('uses the bounded fallback maximum when the series total is unknown', async () => {
    list.mockResolvedValue(listResponse([issue({ id: 1, issue_number: '1' })]))
    renderDialog({ currentIssueNumber: null, totalIssues: null })
    const input = await screen.findByLabelText(/what issue are you currently on/i)
    await userEvent.clear(input)
    await userEvent.type(input, '999')
    await userEvent.click(screen.getByRole('button', { name: 'Increase issue number' }))
    expect(input).toHaveValue('999')
  })
})