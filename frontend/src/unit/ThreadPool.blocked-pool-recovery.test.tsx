import { render, screen, waitFor } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { BlockedPoolRecovery } from '../pages/RollPage/components/BlockedPoolRecovery'
import { ThreadPool } from '../pages/RollPage/components/ThreadPool'
import { threadIssueRoutePath } from '../utils/threadRoutes'
import { useBlockedPoolRecovery } from '../pages/RollPage/useBlockedPoolRecovery'
import { readingBoundariesApi } from '../services/api-reading-boundaries'
import { threadsApi } from '../services/api-threads'
import type { BoundaryIssue, ReadingBoundaryExplanation } from '../services/api-reading-boundaries'
import type { ThreadListResponse } from '../types'

const waitingIssue: BoundaryIssue = {
  issue_id: 501,
  thread_id: 7,
  thread_title: 'Saga',
  issue_number: '12',
  volume_label: null,
  label: 'Saga #12',
  reading_lists: [{ list_id: 9, name: 'Main run', mode: 'strict' }],
}

function explanation(
  reason: string,
  state: ReadingBoundaryExplanation['state'] = 'blocked',
  threadId = 3,
): ReadingBoundaryExplanation {
  return {
    thread_id: threadId,
    state,
    summary: 'Waiting on an earlier issue',
    next: null,
    blockers: [{
      kind: 'strict_order',
      origin: 'reading_list',
      reason,
      waiting_on: [waitingIssue],
      editor: { kind: 'reading_list', label: 'Review reading order', list_id: 9, thread_id: 7, issue_id: 501 },
    }],
  }
}

function queueThread(id: number, status: string): ThreadListResponse['threads'][number] {
  return {
    blocking_reasons: [],
    created_at: '2026-01-01T00:00:00Z',
    id,
    is_blocked: false,
    issues_remaining: 3,
    last_activity_at: null,
    queue_position: id,
    status,
    title: `Series ${id}`,
    manual_creator_credits: [],
    tags: [],
  }
}

function pool(node: React.ReactNode) {
  return render(
    <MemoryRouter>
      <ThreadPool
        pool={[]}
        dieSize={6}
        isRatingView={false}
        selectedThreadId={null}
        emptyPoolReason="all_blocked"
        snoozedThreads={[]}
        snoozedExpanded={false}
        onThreadClick={vi.fn()}
        onUnsnooze={vi.fn()}
        onToggleSnoozed={vi.fn()}
        unsnoozeIsPending={false}
        blockedRecovery={node}
      />
    </MemoryRouter>,
  )
}

describe('Roll all-blocked empty state recovery (#6156)', () => {
  it('names the first readable comic, the verbatim reason and the same editor links', () => {
    pool(
      <BlockedPoolRecovery
        explanation={explanation('Strict order: Saga #12 comes first')}
        isPending={false}
        isError={false}
        retry={vi.fn()}
      />,
    )

    const comic = screen.getAllByRole('link', { name: /Open Saga issue #12/ })[0]
    expect(comic).toHaveAttribute('href', threadIssueRoutePath(7, 501))
    expect(screen.getAllByText('Strict order: Saga #12 comes first').length).toBeGreaterThan(0)
    const review = screen.getByTestId('recovery-review-reading-order')
    expect(review).toHaveAttribute('href', '/reading-lists/9')
    expect(review).toHaveClass('min-h-11')
    expect(screen.getByRole('button', { name: 'Go to My Comics' })).toBeInTheDocument()
    expect(screen.getByText(/Series are waiting on earlier issues/i)).toBeInTheDocument()
    expect(screen.queryByText(/501/)).not.toBeInTheDocument()
  })

  it('links a prerequisite blocker to the prerequisite editor', () => {
    pool(
      <BlockedPoolRecovery
        explanation={explanation('Reader prerequisite: read Saga #12 first')}
        isPending={false}
        isError={false}
        retry={vi.fn()}
      />,
    )
    expect(screen.getByTestId('recovery-edit-blocked-prerequisite')).toHaveAttribute(
      'href',
      '/thread/7?prerequisites=1',
    )
  })

  it('renders no link for an unknown reason and nothing when no blocker is named', () => {
    const { container } = pool(
      <BlockedPoolRecovery
        explanation={explanation('Something unrecognised')}
        isPending={false}
        isError={false}
        retry={vi.fn()}
      />,
    )
    expect(screen.queryByTestId('recovery-review-reading-order')).not.toBeInTheDocument()
    expect(screen.queryByTestId('recovery-edit-blocked-prerequisite')).not.toBeInTheDocument()
    container.remove()
    const empty = render(
      <MemoryRouter>
        <BlockedPoolRecovery explanation={null} isPending={false} isError={false} retry={vi.fn()} />
      </MemoryRouter>,
    )
    expect(empty.container).toBeEmptyDOMElement()
  })

  it('offers a retry when the boundary read fails', () => {
    const retry = vi.fn()
    pool(<BlockedPoolRecovery explanation={null} isPending={false} isError retry={retry} />)
    screen.getByRole('button', { name: 'Retry reading boundaries' }).click()
    expect(retry).toHaveBeenCalledOnce()
  })
})

describe('useBlockedPoolRecovery', () => {
  beforeEach(() => vi.restoreAllMocks())

  function Probe({ enabled }: { enabled: boolean }) {
    const state = useBlockedPoolRecovery(enabled)
    return <p data-testid="out">{state.explanation ? `thread ${state.explanation.thread_id}` : 'none'}</p>
  }

  function mount(enabled: boolean) {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    return render(
      <QueryClientProvider client={client}>
        <Probe enabled={enabled} />
      </QueryClientProvider>,
    )
  }

  it('does not read anything while the pool is not all-blocked', () => {
    const list = vi.spyOn(threadsApi, 'list')
    const batch = vi.spyOn(readingBoundariesApi, 'batch')
    mount(false)
    expect(list).not.toHaveBeenCalled()
    expect(batch).not.toHaveBeenCalled()
  })

  it('uses one bounded queue page and one boundary batch, picking the first blocked series', async () => {
    const list = vi.spyOn(threadsApi, 'list').mockResolvedValue({
      active_count: 2,
      filtered_count: 3,
      threads: [queueThread(1, 'completed'), queueThread(2, 'active'), queueThread(3, 'active')],
    })
    const batch = vi.spyOn(readingBoundariesApi, 'batch').mockResolvedValue({
      evaluator: 'enabled',
      threads: {
        2: explanation('Not blocked', 'available', 2),
        3: explanation('Strict order: Saga #12 comes first'),
      },
    })
    mount(true)
    await waitFor(() => expect(screen.getByTestId('out')).toHaveTextContent('thread 3'))
    expect(list).toHaveBeenCalledTimes(1)
    expect(list).toHaveBeenCalledWith({ sort: 'position', page_size: 50 }, null, {
      signal: expect.any(AbortSignal),
    })
    expect(batch).toHaveBeenCalledTimes(1)
    expect(batch).toHaveBeenCalledWith([2, 3])
  })
})
