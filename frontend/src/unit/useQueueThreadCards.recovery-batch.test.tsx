import { act, fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useQueueThreadCards } from '../pages/QueuePage/useQueueThreadCards'
import { createMockThread } from './queueThreadCardTestUtils'
import { PositionMenuProvider } from '../contexts/PositionMenuProvider'
import { ToastProvider } from '../contexts/ToastProvider'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'
import type { ThreadListItem } from '../types'
import { queryKeys } from '../query/queryKeys'

let transport: ReadingListTransport

type QueueThreadCardsParams = Parameters<typeof useQueueThreadCards>[0]

const threads: ThreadListItem[] = [
  createMockThread({ id: 1, title: 'Saga', is_blocked: true, blocking_reasons: ['blocked'] }),
  createMockThread({ id: 2, title: 'Other', is_blocked: true, blocking_reasons: ['blocked'] }),
  createMockThread({ id: 3, title: 'Available' }),
]

function boundaryFor(threadId: number, issueId: number, reason: string) {
  const waitingOn = threadId === 1
    ? [{
        issue_id: issueId + 1,
        thread_id: threadId,
        issue_number: `${issueId + 1}`,
        thread_title: `Series ${threadId}`,
        label: `Series ${threadId} #${issueId + 1}`,
        reading_lists: [{ list_id: 12, name: 'Julix', mode: 'strict' as const }],
      }]
    : [{
        issue_id: issueId,
        thread_id: threadId,
        issue_number: `${issueId}`,
        thread_title: `Series ${threadId}`,
        label: `Series ${threadId} #${issueId}`,
        reading_lists: [],
      }]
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
  actions.pendingMoves = {}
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
  })
  return <>{threads.map((thread, index) => renderThreadCard(thread, index))}</>
}

async function expandDetails(title: string) {
  fireEvent.click(await screen.findByRole('button', { name: `Show details for ${title}` }))
}

// Expand several blocked rows in one batched update so their detail requests
// are combined into a single bounded cards batch (#6158).
async function expandBlocked(...titles: string[]) {
  const toggles = await Promise.all(titles.map((title) =>
    screen.findByRole('button', { name: `Show details for ${title}` })),
  )
  act(() => {
    for (const toggle of toggles) fireEvent.click(toggle)
  })
}

function renderQueue() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  render(
    <QueryClientProvider client={queryClient}>
      <ToastProvider>
        <PositionMenuProvider>
          <MemoryRouter>
            <Harness />
          </MemoryRouter>
        </PositionMenuProvider>
      </ToastProvider>
    </QueryClientProvider>,
  )
  return queryClient
}

beforeEach(() => {
  const handlers: HandlerMap = {
    'POST /api/v2/reading-boundaries': () => ({
      data: {
        evaluator: 'enabled',
        threads: {
          1: boundaryFor(1, 56, 'Strict order in Julix: waiting on Other #2'),
          2: boundaryFor(2, 90, 'Potential duplicate issue detected'),
        },
      },
    }),
    'POST /api/v2/issues/cards': (request) => {
      const body = jsonBody<{ issue_ids: number[] }>(request)
      const owned = [
        { issue_id: 56, thread_id: 1, thread_title: 'Saga', issue_number: '56', status: 'unread', mapping_state: 'unmapped', has_confirmed_identity: false, cover_image_url: null },
        { issue_id: 57, thread_id: 1, thread_title: 'Saga', issue_number: '57', status: 'unread', mapping_state: 'confirmed', has_confirmed_identity: true, cover_image_url: 'https://example.test/cover57.jpg' },
        { issue_id: 90, thread_id: 2, thread_title: 'Other', issue_number: '90', status: 'unread', mapping_state: 'confirmed', has_confirmed_identity: true, cover_image_url: null },
      ]
      return { data: { items: owned.filter((card) => body.issue_ids.includes(card.issue_id)) } }
    },
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

describe('Queue recovery links batch their cards (#6158)', () => {
  it('requests no cards for collapsed blocked rows, then one bounded batch on expand', async () => {
    renderQueue()

    // Collapsed rows never request detail data that is only shown expanded (#7827).
    expect(transport.calls('POST /api/v2/issues/cards')).toHaveLength(0)

    const sagaToggle = await screen.findByRole('button', { name: 'Show details for Saga' })
    const otherToggle = await screen.findByRole('button', { name: 'Show details for Other' })
    act(() => {
      fireEvent.click(sagaToggle)
      fireEvent.click(otherToggle)
    })

    // Both blocked rows share a single batch; the unblocked row adds no id.
    await waitFor(() => expect(transport.calls('POST /api/v2/issues/cards')).toHaveLength(1))
    expect(jsonBody<{ issue_ids: number[] }>(transport.calls('POST /api/v2/issues/cards')[0]!).issue_ids).toEqual([56, 57, 90])
  })

  it('renders the blocker cover before clicking with no per-row requests', async () => {
    renderQueue()
    await expandBlocked('Saga', 'Other')

    const cover = await screen.findByRole('img', { name: 'Cover for Saga #57' })
    expect(cover).toHaveAttribute('src', 'https://example.test/cover57.jpg')
    expect(screen.queryByLabelText('No cover for Saga #57')).not.toBeInTheDocument()
    expect(screen.getByLabelText('No cover for Other #90')).toBeInTheDocument()
    expect(transport.calls('POST /api/v2/issues/cards')).toHaveLength(1)
    expect(jsonBody<{ issue_ids: number[] }>(transport.calls('POST /api/v2/issues/cards')[0]!).issue_ids).toEqual([56, 57, 90])
  })

  it('does not announce missing artwork while the single batch is in flight', async () => {
    let release!: () => void
    const gate = new Promise<void>((resolve) => { release = resolve })
    const serveCards = transport.handlers['POST /api/v2/issues/cards']!
    transport.handlers['POST /api/v2/issues/cards'] = async (request) => {
      await gate
      return serveCards(request)
    }
    renderQueue()
    await expandBlocked('Saga', 'Other')
    try {
      const trigger = await screen.findByTestId('issue-card-trigger-57')
      expect(trigger).not.toHaveTextContent('No cover')
      expect(transport.calls('POST /api/v2/issues/cards')).toHaveLength(1)
    } finally {
      release()
    }

    expect(await screen.findByRole('img', { name: 'Cover for Saga #57' })).toBeInTheDocument()
    expect(await screen.findByLabelText('No cover for Other #90')).toBeInTheDocument()
    expect(transport.calls('POST /api/v2/issues/cards')).toHaveLength(1)
  })

  it('shows "No cover" for a waiting issue that the settled batch leaves out', async () => {
    // Issue 57 has no card in this answer, so the batch settles without it.
    transport.handlers['POST /api/v2/issues/cards'] = () => ({
      data: {
        items: [
          { issue_id: 56, thread_id: 1, thread_title: 'Saga', issue_number: '56', status: 'unread', mapping_state: 'unmapped', has_confirmed_identity: false, cover_image_url: null },
          { issue_id: 90, thread_id: 2, thread_title: 'Other', issue_number: '90', status: 'unread', mapping_state: 'confirmed', has_confirmed_identity: true, cover_image_url: null },
        ],
      },
    })
    renderQueue()
    await expandDetails('Saga')

    const trigger = await screen.findByTestId('issue-card-trigger-57')
    await waitFor(() => expect(trigger).toHaveTextContent('No cover'))
    expect(transport.calls('POST /api/v2/issues/cards')).toHaveLength(1)
  })

  it('does not announce "No cover" when the single batch fails', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    transport.handlers['POST /api/v2/issues/cards'] = () => ({
      status: 500,
      data: { detail: 'cards unavailable' },
    })
    const queryClient = renderQueue()
    await expandDetails('Saga')

    const trigger = await screen.findByTestId('issue-card-trigger-57')
    // Wait until the batch query itself has settled in error, not merely
    // until its request was recorded, so the assertion runs after the
    // settled state would have been derived.
    await waitFor(() => {
      const state = queryClient.getQueryCache().findAll({
        queryKey: queryKeys.issueCards.list([56, 57]),
      })[0]?.state
      expect(state?.status).toBe('error')
    })
    expect(trigger).not.toHaveTextContent('No cover')
    expect(screen.queryByLabelText('No cover for Saga #57')).not.toBeInTheDocument()
    expect(screen.queryByLabelText('No cover for Other #90')).not.toBeInTheDocument()
    expect(transport.calls('POST /api/v2/issues/cards')).toHaveLength(1)
  })

  it('renders the snooze action with its plain label and no emoji icon', async () => {
    const user = userEvent.setup()
    renderQueue()

    const triggers = await screen.findAllByRole('button', { name: /series actions/i })
    expect(triggers).toHaveLength(threads.length)
    for (const trigger of triggers) {
      await user.click(trigger)
      const snooze = await screen.findByRole('menuitem', { name: /^snooze$/i })
      // Plain text label only: no emoji glyph rides along with the word.
      expect(snooze.textContent?.trim()).toBe('Snooze')
      await user.keyboard('{Escape}')
    }
  })

  it('renders the boundary- and card-derived links the Reading List reader renders', async () => {
    renderQueue()
    await expandDetails('Saga')

    // Boundary-derived: order editor link.
    const orderLink = await screen.findByTestId('recovery-review-reading-order')
    expect(orderLink).toHaveAttribute('href', '/reading-lists/12')
    // Card-derived: only the batched mapping state can emit this link, so it
    // proves the bounded batch feeds the Queue row's derivation.
    const mappingLink = await screen.findByTestId('recovery-map-exact-issue')
    expect(mappingLink).toHaveAttribute('href', '/thread/1?issue=56#issue-56')

    expect(screen.queryByTestId('recovery-undo-bulk-action')).not.toBeInTheDocument()
  })
})
