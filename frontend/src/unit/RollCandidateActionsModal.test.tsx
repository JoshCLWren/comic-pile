import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { RollCandidateActionsModal } from '../pages/RollPage/components/RollCandidateActionsModal'
import { issuesApi } from '../services/api-issues'
import { issueCardsApi, type IssueCard } from '../services/issueCardsApi'
import type { RollPoolThread } from '../types/roll'
import { cast } from '../utils/cast'

const listIssues = vi.spyOn(issuesApi, 'list')
const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards')
const patchIssue = vi.spyOn(issueCardsApi, 'patchIssue')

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
  return render(<QueryClientProvider client={queryClient}>{node}</QueryClientProvider>)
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
      onAction={vi.fn()}
      {...overrides}
    />
  )
}

beforeEach(() => {
  listIssues.mockReset()
  fetchCards.mockReset()
  patchIssue.mockReset()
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

    await userEvent.click(screen.getByRole('button', { name: 'Read in the reader' }))
    expect(onAction).toHaveBeenCalledExactlyOnceWith('read', 88)

    await userEvent.click(screen.getByRole('button', { name: 'Close modal' }))
    expect(onClose).toHaveBeenCalledTimes(1)
    expect(onAction).toHaveBeenCalledTimes(1)
    expect(patchIssue).not.toHaveBeenCalled()
  })

  it('exposes Stop reading for the exact series without leaving Roll (#6746)', async () => {
    setup(modal(knownThread))

    await userEvent.click(screen.getByRole('button', { name: 'Stop reading Saga' }))
    const dialog = await screen.findByTestId('stop-reading-dialog')
    expect(within(dialog).getByTestId('stop-reading-content')).toHaveTextContent('Stop reading Saga?')
    expect(within(dialog).getByTestId('confirm-stop-reading')).toBeInTheDocument()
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
    await userEvent.click(screen.getByRole('button', { name: 'Read in the reader' }))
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
    expect(screen.queryByRole('button', { name: 'Read in the reader' })).not.toBeInTheDocument()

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

    await userEvent.click(screen.getByRole('button', { name: 'Read in the reader' }))
    expect(onAction).toHaveBeenCalledExactlyOnceWith('read')
  })

  it('only enables Snooze for the pending Roll series', () => {
    const { rerender } = setup(modal(knownThread, { pendingThreadId: 999 }))
    const snooze = screen.getByRole('button', { name: 'Snooze' })
    expect(snooze).toBeDisabled()

    rerender(
      <QueryClientProvider client={new QueryClient()}>
        <RollCandidateActionsModal
          isOpen
          thread={knownThread}
          pendingThreadId={71}
          snoozedThreads={[]}
          onClose={vi.fn()}
          onAction={vi.fn()}
        />
      </QueryClientProvider>,
    )
    expect(screen.getByRole('button', { name: 'Snooze' })).toBeEnabled()
  })
})
