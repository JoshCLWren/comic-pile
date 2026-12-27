import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { RollCandidateActionsModal } from '../pages/RollPage/components/RollCandidateActionsModal'
import { ToastProvider } from '../contexts/ToastProvider'
import { issuesApi } from '../services/api-issues'
import { threadsApi } from '../services/api-threads'
import { issueCardsApi, type IssueCard } from '../services/issueCardsApi'
import type { RollPoolThread } from '../types/roll'
import { cast } from '../utils/cast'

const listIssues = vi.spyOn(issuesApi, 'list')
const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards')
const patchIssue = vi.spyOn(issueCardsApi, 'patchIssue')
const stopReadingSeries = vi.spyOn(threadsApi, 'stopReadingSeries')
const resumeReadingSeries = vi.spyOn(threadsApi, 'resumeReadingSeries')

const issueCard: IssueCard = {
  issue_id: 88,
  thread_id: 71,
  thread_title: 'Saga',
  issue_number: '12',
  status: 'unread',
  rating: null,
  read_at: null,
  mapping_state: 'unmapped',
  has_confirmed_identity: false,
  comicvine_issue_id: null,
  cover_image_url: 'https://example.test/saga-12.jpg',
}

const knownThread: RollPoolThread = {
  id: 71,
  title: 'Saga',
  issue_id: 88,
  issue_number: '12',
}

const pickerThread: RollPoolThread = {
  id: 71,
  title: 'Saga',
  issue_number: '12',
}

function issueList(issues: Array<{ id: number; issue_number: string; status: 'unread' | 'read' }>) {
  return cast<Awaited<ReturnType<typeof issuesApi.list>>>({
    issues,
    next_page_token: null,
  })
}

function setup(node: React.ReactNode) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  return render(
    <QueryClientProvider client={queryClient}>
      <ToastProvider>{node}</ToastProvider>
    </QueryClientProvider>,
  )
}

function modal(
  thread: RollPoolThread,
  overrides: Partial<Parameters<typeof RollCandidateActionsModal>[0]> = {},
) {
  return (
    <RollCandidateActionsModal
      isOpen
      thread={thread}
      pendingThreadId={null}
      snoozedThreads={[]}
      onClose={vi.fn()}
      onActionDone={vi.fn()}
      onAction={vi.fn()}
      {...overrides}
    />
  )
}

beforeEach(() => {
  listIssues.mockReset()
  fetchCards.mockReset()
  patchIssue.mockReset()
  stopReadingSeries.mockReset()
  resumeReadingSeries.mockReset()
  fetchCards.mockResolvedValue([issueCard])
  patchIssue.mockRejectedValue(new Error('Unexpected issue write'))
})

describe('Roll candidate actions surface (#6032)', () => {
  it('uses an already-known exact issue without a lookup and writes nothing on open or close', async () => {
    const onClose = vi.fn()
    const onAction = vi.fn()
    setup(modal(knownThread, { onClose, onAction }))

    expect(screen.getByTestId('roll-candidate-exact-identity')).toHaveTextContent(
      'Exact issue: Saga #12 · issue id 88',
    )
    expect(listIssues).not.toHaveBeenCalled()
    expect(onClose).not.toHaveBeenCalled()
    expect(onAction).not.toHaveBeenCalled()
    expect(patchIssue).not.toHaveBeenCalled()

    await userEvent.click(screen.getByRole('button', { name: 'Read now' }))
    expect(onAction).toHaveBeenCalledExactlyOnceWith('read', 88)

    await userEvent.click(screen.getByRole('button', { name: 'Close modal' }))
    expect(onClose).toHaveBeenCalledTimes(1)
    expect(onAction).toHaveBeenCalledTimes(1)
    expect(patchIssue).not.toHaveBeenCalled()
  })

  it('resolves one bounded next-unread issue and never adopts a different card id', async () => {
    listIssues.mockResolvedValue(issueList([{ id: 88, issue_number: '12', status: 'unread' }]))
    fetchCards.mockResolvedValue([{
      ...issueCard,
      issue_id: 999,
      thread_title: 'Other Series',
      issue_number: '1',
      cover_image_url: 'https://example.test/other.jpg',
      rating: 5,
    }])
    setup(modal(pickerThread))

    await waitFor(() => {
      expect(screen.getByTestId('roll-candidate-exact-identity')).toHaveTextContent('issue id 88')
    })
    expect(listIssues).toHaveBeenCalledExactlyOnceWith(71, { status: 'unread', page_size: 1 })
    expect(fetchCards).toHaveBeenCalledExactlyOnceWith([88])
    expect(screen.getByTestId('comic-issue-card')).toHaveAttribute('aria-label', 'Issue Saga #12')
    expect(screen.queryByRole('img', { name: 'Cover for Other Series #1' })).not.toBeInTheDocument()
    expect(screen.queryByText('Rated 5')).not.toBeInTheDocument()
  })

  it('prefers the lookup-resolved issue number over the picker projection in the identity line', async () => {
    listIssues.mockResolvedValue(issueList([{ id: 88, issue_number: '7', status: 'unread' }]))
    fetchCards.mockResolvedValue([{ ...issueCard, issue_number: '7' }])
    setup(modal(pickerThread))

    await waitFor(() => {
      expect(screen.getByTestId('roll-candidate-exact-identity')).toHaveTextContent(
        'Exact issue: Saga #7 · issue id 88',
      )
    })
  })

  it('carries the lookup-resolved issue id into the reader handoff', async () => {
    listIssues.mockResolvedValue(issueList([{ id: 88, issue_number: '7', status: 'unread' }]))
    fetchCards.mockResolvedValue([{ ...issueCard, issue_number: '7' }])
    const onAction = vi.fn()
    setup(modal(pickerThread, { onAction }))

    await waitFor(() => {
      expect(screen.getByTestId('roll-candidate-exact-identity')).toHaveTextContent('issue id 88')
    })
    await userEvent.click(screen.getByRole('button', { name: 'Read now' }))
    expect(onAction).toHaveBeenCalledExactlyOnceWith('read', 88)
  })

  it('shows one status loader and no urgent alert while the bounded lookup is pending', async () => {
    let resolveList: (value: Awaited<ReturnType<typeof issuesApi.list>>) => void = () => {}
    listIssues.mockImplementation(
      () => new Promise<Awaited<ReturnType<typeof issuesApi.list>>>((resolve) => {
        resolveList = resolve
      }),
    )
    setup(modal(pickerThread))

    expect(screen.getAllByRole('status')).toHaveLength(1)
    expect(screen.getAllByRole('status')[0]).toHaveTextContent('Loading the exact unread issue…')
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Read now' })).not.toBeInTheDocument()

    resolveList(issueList([]))
    await waitFor(() => {
      expect(screen.getByRole('alert')).toHaveTextContent('no substitute issue is created here')
    })
  })

  it('offers a bounded retry when exact issue lookup fails without fabricating an issue', async () => {
    listIssues
      .mockRejectedValueOnce(new Error('Issue lookup failed'))
      .mockResolvedValueOnce(issueList([{ id: 88, issue_number: '12', status: 'unread' }]))
    setup(modal(pickerThread))

    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent('Issue lookup failed')
    expect(screen.queryByTestId('roll-candidate-exact-identity')).not.toBeInTheDocument()

    await userEvent.click(screen.getByRole('button', { name: 'Retry issue lookup' }))
    await waitFor(() => {
      expect(screen.getByTestId('roll-candidate-exact-identity')).toHaveTextContent('issue id 88')
    })
    expect(listIssues).toHaveBeenCalledTimes(2)
    expect(listIssues).toHaveBeenNthCalledWith(2, 71, { status: 'unread', page_size: 1 })
    expect(patchIssue).not.toHaveBeenCalled()
  })

  it('keeps an empty lookup explicit and requires a separate reader handoff', async () => {
    listIssues.mockResolvedValue(issueList([]))
    const onAction = vi.fn()
    setup(modal(pickerThread, { onAction }))

    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent('no substitute issue is created here')
    expect(screen.queryByTestId('roll-candidate-exact-identity')).not.toBeInTheDocument()
    expect(screen.queryByTestId('comic-issue-card')).not.toBeInTheDocument()
    expect(onAction).not.toHaveBeenCalled()
    expect(patchIssue).not.toHaveBeenCalled()

    await userEvent.click(screen.getByRole('button', { name: 'Read now' }))
    expect(onAction).toHaveBeenCalledExactlyOnceWith('read')
  })

  it('shows the primary actions first, keeps More collapsed, and removes the misleading read label', async () => {
    setup(modal(knownThread))

    for (const name of ['Read now', 'Stop reading Saga', 'Snooze', 'Move to Front', 'Rate / Mark read']) {
      expect(screen.getByRole('button', { name })).toBeInTheDocument()
    }
    expect(screen.queryByRole('button', { name: 'Read in the reader' })).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'More' })).toHaveAttribute('aria-expanded', 'false')
    expect(screen.queryByRole('button', { name: 'Set Current Issue' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Edit Series' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Move to Back' })).not.toBeInTheDocument()

    await userEvent.click(screen.getByRole('button', { name: 'Rate / Mark read' }))
    expect(screen.getByTestId('comic-issue-rating-editor')).toHaveFocus()
    expect(screen.getByRole('button', { name: 'Stop reading Saga' })).toBeEnabled()
  })

  it('closes the sheet and offers Undo after Stop reading succeeds', async () => {
    stopReadingSeries.mockResolvedValue(cast({ affected_thread_ids: [71], abandoned_issue_ids: [88] }))
    resumeReadingSeries.mockResolvedValue(cast({ restored_thread_ids: [71] }))
    const onActionDone = vi.fn()
    setup(modal(knownThread, { onActionDone }))

    await userEvent.click(screen.getByRole('button', { name: 'Stop reading Saga' }))
    await userEvent.click(await screen.findByRole('button', { name: 'Stop reading “Saga”' }))

    await waitFor(() => expect(onActionDone).toHaveBeenCalledTimes(1))
    expect(stopReadingSeries).toHaveBeenCalledExactlyOnceWith({ thread_id: 71 })
    expect(await screen.findByText('Stopped Saga.')).toBeInTheDocument()

    await userEvent.click(screen.getByRole('button', { name: 'Undo' }))
    await waitFor(() => expect(resumeReadingSeries).toHaveBeenCalledExactlyOnceWith({ thread_id: 71 }))
  })

  it('closes the sheet and offers Undo after Mark read succeeds', async () => {
    const receipt = cast<Awaited<ReturnType<typeof issueCardsApi.patchIssue>>>({
      issue: { ...issueCard, status: 'read', rating: 4 },
      thread: { thread_id: 71, issues_remaining: 0, status: 'completed' },
      read_event_created: true,
      rating_event_created: false,
      replayed: false,
    })
    patchIssue.mockResolvedValue(receipt)
    const onActionDone = vi.fn()
    setup(modal(knownThread, { onActionDone }))

    await userEvent.click(screen.getByRole('button', { name: 'Rate / Mark read' }))
    const editor = screen.getByTestId('comic-issue-rating-editor')
    expect(editor).toHaveFocus()
    fireEvent.change(screen.getByRole('slider'), { target: { value: '4' } })
    await userEvent.click(screen.getByRole('button', { name: 'Mark read & save' }))

    await waitFor(() => expect(onActionDone).toHaveBeenCalledTimes(1))
    expect(patchIssue).toHaveBeenCalledTimes(1)
    expect(await screen.findByText('Marked Saga #12 read.')).toBeInTheDocument()

    patchIssue.mockResolvedValue(cast({ ...receipt, issue: { ...receipt.issue, status: 'unread' } }))
    await userEvent.click(screen.getByRole('button', { name: 'Undo' }))
    await waitFor(() => expect(patchIssue).toHaveBeenCalledTimes(2))
    expect(patchIssue.mock.calls[1]?.[1]).toMatchObject({ status: 'unread' })
  })

  it('only enables Snooze for the pending Roll series', () => {
    const { rerender } = setup(modal(knownThread, { pendingThreadId: 999 }))
    const snooze = screen.getByRole('button', { name: 'Snooze' })
    expect(snooze).toBeDisabled()

    rerender(
      <QueryClientProvider client={new QueryClient()}>
        <ToastProvider>
          <RollCandidateActionsModal
            isOpen
            thread={knownThread}
            pendingThreadId={71}
            snoozedThreads={[]}
            onClose={vi.fn()}
            onActionDone={vi.fn()}
            onAction={vi.fn()}
          />
        </ToastProvider>
      </QueryClientProvider>,
    )
    expect(screen.getByRole('button', { name: 'Snooze' })).toBeEnabled()
  })
})
