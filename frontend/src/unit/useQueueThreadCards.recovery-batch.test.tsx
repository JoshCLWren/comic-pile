import { render, screen, waitFor } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { useQueueThreadCards } from '../pages/QueuePage/useQueueThreadCards'
import { useReadingBoundaries } from '../hooks/useReadingBoundaries'
import { issueCardsApi } from '../services/issueCardsApi'
import { createMockThread } from './queueThreadCardTestUtils'
import type { ThreadListItem } from '../types'

vi.mock('../components/Tooltip', () => ({ default: ({ children }: { children: React.ReactNode }) => <>{children}</> }))
vi.mock('../components/MarqueeTitle', () => ({ MarqueeTitle: ({ title }: { title: string }) => <span>{title}</span> }))
vi.mock('../pages/QueuePage/QueueNextIssueCard', () => ({ default: () => null }))
vi.mock('../components/QueueMapSeriesDialog', () => ({ default: () => null }))
vi.mock('../components/PositionMenu', () => ({
  default: ({ snoozeIcon, snoozeLabel }: { snoozeIcon?: string; snoozeLabel?: string }) => (
    <div
      data-testid="mock-position-menu"
      data-snooze-icon={snoozeIcon ?? ''}
      data-snooze-label={snoozeLabel ?? ''}
    />
  ),
}))
vi.mock('../hooks/useReadingBoundaries', () => ({ useReadingBoundaries: vi.fn() }))
vi.mock('../pages/QueuePage/useQueueCrossovers', () => ({
  useQueueCrossovers: () => ({ groupsForThread: () => [], isPending: false, hasError: false }),
}))
vi.mock('../services/issueCardsApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../services/issueCardsApi')>()),
  issueCardsApi: { fetchCards: vi.fn() },
}))

const mockedUseReadingBoundaries = vi.mocked(useReadingBoundaries)
const mockedFetchCards = vi.mocked(issueCardsApi.fetchCards)

type QueueThreadCardsParams = Parameters<typeof useQueueThreadCards>[0]

const threads: ThreadListItem[] = [
  createMockThread({ id: 1, title: 'Saga', is_blocked: true, blocking_reasons: ['blocked'] }),
  createMockThread({ id: 2, title: 'Other', is_blocked: true, blocking_reasons: ['blocked'] }),
  createMockThread({ id: 3, title: 'Available' }),
]

function boundaryFor(threadId: number, issueId: number, reason: string) {
  const waitingOn = threadId === 1
    ? [{
        issue_id: issueId,
        thread_id: threadId,
        issue_number: `${issueId}`,
        thread_title: `Series ${threadId}`,
        label: `Series ${threadId} #${issueId}`,
        reading_lists: [{ list_id: 12, name: 'Julix', mode: 'strict' as const }],
      }]
    : []
  return {
    thread_id: threadId,
    state: 'blocked' as const,
    summary: 'Blocked',
    next: {
      issue: {
        issue_id: issueId,
        thread_id: threadId,
        issue_number: `${issueId}`,
        thread_title: `Series ${threadId}`,
        label: `Series ${threadId} #${issueId}`,
        reading_lists: [],
      },
    },
    blockers: [
      {
        kind: 'strict_order' as const,
        origin: 'reading_list' as const,
        reason,
        waiting_on: waitingOn,
      },
    ],
  }
}

function Harness() {
  // SAFETY: only the render-time drag accessors run here, as inert stubs
  const actions = {} as QueueThreadCardsParams['actions']
  actions.handleDragStart = () => () => {}
  actions.handleDragOver = () => () => {}
  actions.handleDrop = () => () => {}
  // SAFETY: no modal opens while these rows render
  const modals = {} as QueueThreadCardsParams['modals']
  const { renderThreadCard } = useQueueThreadCards({
    actions,
    activeThreads: threads,
    modals,
    rollState: null,
    pendingThreadId: null,
  })
  return <>{threads.map((thread, index) => renderThreadCard(thread, index))}</>
}

function renderQueue() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter>
        <Harness />
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

describe('Queue recovery links batch their cards (#6158)', () => {
  beforeEach(() => {
    mockedUseReadingBoundaries.mockReset()
    // SAFETY: this harness reads only data, isPending, isError and refetch
    mockedUseReadingBoundaries.mockReturnValue({
      data: {
        evaluator: 'enabled',
        threads: {
          1: boundaryFor(1, 56, 'Strict order in Julix: waiting on Other #2'),
          2: boundaryFor(2, 90, 'Potential duplicate issue detected'),
        },
      },
      isPending: false,
      isError: false,
      refetch: vi.fn(),
    } as never)
    mockedFetchCards.mockReset()
    // SAFETY: partial card payloads carry only the fields the derivation reads
    mockedFetchCards.mockResolvedValue([
      { issue_id: 56, mapping_state: 'unmapped', has_confirmed_identity: false, issue_number: '56', status: 'unread' },
      { issue_id: 90, mapping_state: 'confirmed', has_confirmed_identity: true, issue_number: '90', status: 'unread' },
    ] as never)
  })

  it('issues one bounded cards request for every visible blocked row', async () => {
    renderQueue()

    await waitFor(() => expect(mockedFetchCards).toHaveBeenCalledTimes(1))
    // Both blocked rows share a single batch; the unblocked row adds no id.
    expect(mockedFetchCards).toHaveBeenCalledWith([56, 90])
  })

  it('renders the snooze action with its plain label and no emoji icon', async () => {
    renderQueue()

    const menus = await screen.findAllByTestId('mock-position-menu')
    expect(menus).toHaveLength(threads.length)
    for (const menu of menus) {
      expect(menu).toHaveAttribute('data-snooze-label', 'Snooze')
      expect(menu).toHaveAttribute('data-snooze-icon', '')
    }
  })

  it('renders the boundary- and card-derived links the Reading List reader renders', async () => {
    renderQueue()

    // Boundary-derived: order editor link and duplicate reconciliation.
    const orderLink = await screen.findByTestId('recovery-review-reading-order')
    expect(orderLink).toHaveAttribute('href', '/reading-lists/12')
    const duplicateLink = await screen.findByTestId('recovery-resolve-duplicate')
    expect(duplicateLink).toHaveAttribute('href', '/duplicate-reconciliation')

    // Card-derived: only the batched mapping state can emit this link, so it
    // proves the bounded batch feeds the Queue row's derivation.
    const mappingLink = await screen.findByTestId('recovery-map-exact-issue')
    expect(mappingLink).toHaveAttribute('href', '/thread/1?issue=56#issue-56')

    expect(screen.queryByTestId('recovery-undo-bulk-action')).not.toBeInTheDocument()
  })
})
