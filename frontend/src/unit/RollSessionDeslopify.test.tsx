import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { ToastProvider } from '../contexts/ToastProvider'
import { RollCandidateActionsModal } from '../pages/RollPage/components/RollCandidateActionsModal'
import { ReadingPathPanel } from '../pages/RollPage/components/ReadingPathPanel'
import { ReadingRouteExplanation } from '../pages/RollPage/components/ReadingRouteExplanation'
import { ThreadPool } from '../pages/RollPage/components/ThreadPool'
import { issueCardsApi } from '../services/issueCardsApi'
import type { ConnectedThreadInfo, ReaderContextResponse } from '../types'
import type { RollPoolThread } from '../types/roll'
import type { ReadingOrder } from '../services/api-reading-orders'

const thread: RollPoolThread = {
  id: 71,
  title: 'Saga',
  issue_id: 88,
  issue_number: '12',
}

type ModalProps = Parameters<typeof RollCandidateActionsModal>[0]

function mountModal(overrides: Partial<ModalProps> = {}) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter>
        <ToastProvider>
          <RollCandidateActionsModal
            isOpen
            thread={thread}
            pendingThreadId={71}
            snoozedThreads={[]}
            onClose={vi.fn()}
            onActionDone={vi.fn()}
            onAction={vi.fn()}
            {...overrides}
          />
        </ToastProvider>
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

type PoolProps = Parameters<typeof ThreadPool>[0]

const poolProps: PoolProps = {
  pool: [],
  dieSize: 6,
  isRatingView: false,
  selectedThreadId: null,
  snoozedThreads: [],
  snoozedExpanded: false,
  onThreadClick: vi.fn(),
  onUnsnooze: vi.fn(),
  onToggleSnoozed: vi.fn(),
  unsnoozeIsPending: false,
}

const emptyContext: ReaderContextResponse = {
  issue_id: 1,
  series: {
    identity_source: 'unavailable',
    canonical_series_id: null,
    series_name: null,
    average_rating: null,
    ratings_count: 0,
    previous_issue: null,
    recent_ratings: [],
    highest_rating: null,
    lowest_rating: null,
  },
  crossovers: [],
  local_chain: { issues: [], edges: [] },
}

beforeEach(() => {
  vi.spyOn(issueCardsApi, 'fetchCards').mockResolvedValue([])
})

describe('Roll and Session deslopify regression (#6368)', () => {
  it('keeps every series action labeled and dispatchable after the icon swap', async () => {
    const user = userEvent.setup()
    const onAction = vi.fn()
    mountModal({ onAction })

    for (const [name, action] of [
      ['Move to Front', 'move-front'],
      ['Snooze', 'snooze'],
    ] as const) {
      const button = screen.getByRole('button', { name })
      expect(button).toHaveTextContent(name)
      await user.click(button)
      expect(onAction).toHaveBeenCalledWith(action)
    }

    await user.click(screen.getByRole('button', { name: 'More' }))
    for (const [name, action] of [
      ['Set Current Issue', 'set-current-issue'],
      ['Move to Back', 'move-back'],
      ['Edit Series', 'edit'],
    ] as const) {
      const button = screen.getByRole('button', { name })
      expect(button).toHaveTextContent(name)
      await user.click(button)
      expect(onAction).toHaveBeenCalledWith(action)
    }
  })

  it('switches the snooze control to an unsnooze action without losing its handler', async () => {
    const user = userEvent.setup()
    const onAction = vi.fn()
    mountModal({
      onAction,
      snoozedThreads: [{ id: 71, title: 'Saga' }],
    })

    const unsnooze = screen.getByRole('button', { name: 'Unsnooze' })
    expect(unsnooze).toHaveTextContent('Unsnooze')
    await user.click(unsnooze)
    expect(onAction).toHaveBeenCalledExactlyOnceWith('snooze')
  })

  it('keeps the snoozed disclosure and icon-only unsnooze button operable', async () => {
    const user = userEvent.setup()
    const onToggleSnoozed = vi.fn()
    const onUnsnooze = vi.fn()
    const snoozed = [{ id: 2, title: 'Paused' }]
    const { rerender } = render(
      <MemoryRouter>
        <ThreadPool
          {...poolProps}
          snoozedThreads={snoozed}
          onToggleSnoozed={onToggleSnoozed}
          onUnsnooze={onUnsnooze}
        />
      </MemoryRouter>,
    )

    const disclosure = screen.getByRole('button', { name: /Snoozed \(1\)/ })
    expect(disclosure).toHaveAttribute('aria-expanded', 'false')
    expect(disclosure.querySelector('svg[aria-hidden="true"]')).not.toBeNull()
    await user.click(disclosure)
    expect(onToggleSnoozed).toHaveBeenCalledTimes(1)

    rerender(
      <MemoryRouter>
        <ThreadPool
          {...poolProps}
          snoozedThreads={snoozed}
          snoozedExpanded
          onToggleSnoozed={onToggleSnoozed}
          onUnsnooze={onUnsnooze}
        />
      </MemoryRouter>,
    )
    const unsnooze = screen.getByRole('button', { name: 'Unsnooze this comic' })
    expect(unsnooze.querySelector('svg[aria-hidden="true"]')).not.toBeNull()
    await user.click(unsnooze)
    expect(onUnsnooze).toHaveBeenCalledExactlyOnceWith(2)
  })

  it('exposes the route explanation title and its sections as real headings', () => {
    // SAFETY: the route fixture supplies only the fields the explanation reads.
    const routes = [
      { id: 1, name: 'Avengers path', completed_items: 2, total_items: 8 },
    ] as ReadingOrder[]
    // SAFETY: the connection fixture supplies only the fields the explanation reads.
    const connections = [
      { thread_id: 9, dependency_id: 4, title: 'Prelude', connection_type: 'blocked_by' as const },
    ] as ConnectedThreadInfo[]

    render(
      <ReadingRouteExplanation
        isOpen
        issueId={7}
        issueLabel="Avengers #7"
        readingOrders={routes}
        connectedThreads={connections}
        onClose={vi.fn()}
      />,
    )

    expect(screen.getByRole('heading', { name: 'Why this issue is next', level: 2 })).toBeVisible()
    expect(screen.getByRole('heading', { name: 'Recorded read-first comics', level: 3 })).toBeVisible()
    expect(screen.getByRole('heading', { name: 'Reading-order context', level: 3 })).toBeVisible()
  })

  it('keeps the reading-path anchor labeled while its marker is a decorative icon', () => {
    render(
      <ReadingPathPanel
        context={emptyContext}
        fallbackAnchorLabel="Fallback #99"
        onOpenThread={vi.fn()}
      />,
    )

    const anchor = screen.getByTestId('reading-path-anchor')
    expect(anchor).toHaveAttribute('aria-label', 'Current issue: Fallback #99')
    expect(anchor.querySelector('svg[aria-hidden="true"]')).not.toBeNull()
  })
})
