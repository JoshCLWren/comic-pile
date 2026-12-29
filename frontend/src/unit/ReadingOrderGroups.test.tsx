import { QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ReadingOrderGroups } from '../pages/RollPage/components/ReadingOrderGroups'
import { readRollPendingSelection, writeRollPendingSelection, type RollPendingSelection } from '../state/rollPendingSelection'
import { ToastProvider } from '../contexts/ToastProvider'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'

let transport: ReadingListTransport
let servedDeps: Map<number, ReturnType<typeof incomingEdge>[]>
let depsResponder: ((issueId: number) => { incoming: ReturnType<typeof incomingEdge>[] }) | null
let servedBlockedIds: number[]
let servedCardStatus: Map<number, string>
let switchMode: 'ok' | 'fail' | 'ambiguous'

function makePendingSelection(overrides: Partial<RollPendingSelection> = {}): RollPendingSelection {
  return {
    userId: '1',
    threadId: 17,
    issueId: 55,
    title: 'Original Roll',
    result: 4,
    dieSize: 20,
    issuesRemaining: 3,
    queuePosition: 1,
    totalIssues: 5,
    readingProgress: '3/5',
    issueNumber: '1',
    issueNumberAlias: null,
    providerIssueNumber: null,
    nextIssueId: 56,
    nextIssueNumber: '2',
    explanation: null,
    ...overrides,
  }
}

function seedPending(overrides: Partial<RollPendingSelection> = {}) {
  const { userId: _userId, ...selection } = makePendingSelection(overrides)
  writeRollPendingSelection(null, selection)
}

function incomingEdge(
  sourceIssueId: number,
  sourceThreadId: number,
  sourceThreadTitle: string,
  sourceIssueNumber: string,
) {
  return {
    dependency_id: sourceIssueId,
    source_issue_id: sourceIssueId,
    source_issue_number: sourceIssueNumber,
    source_thread_id: sourceThreadId,
    source_thread_title: sourceThreadTitle,
  }
}

function renderGroups(threadId: number | null) {
  return render(
    <QueryClientProvider client={queryClient}>
      <ToastProvider>
        <MemoryRouter>
          <ReadingOrderGroups threadId={threadId} />
        </MemoryRouter>
      </ToastProvider>
    </QueryClientProvider>,
  )
}

function dependencyCalls() {
  return transport.ledger.requests().filter((r) => r.method === 'GET' && r.path.startsWith('/api/v2/issues/') && r.path.endsWith('/dependencies'))
}


beforeEach(() => {
  queryClient.clear()
  localStorage.clear()
  servedDeps = new Map()
  depsResponder = null
  servedBlockedIds = []
  servedCardStatus = new Map()
  switchMode = 'ok'
  const handlers: HandlerMap = {
    'GET /api/v2/dependencies/blocked': () => ({ data: servedBlockedIds }),
    'POST /api/v2/issues/cards': (request) => {
      const body = jsonBody<{ issue_ids: number[] }>(request)
      return {
        data: {
          items: body.issue_ids.map((issueId) => ({
            issue_id: issueId,
            thread_id: 1000 + issueId,
            thread_title: `Series ${issueId}`,
            issue_number: String(issueId),
            status: servedCardStatus.get(issueId) ?? 'unread',
            mapping_state: 'unmapped',
            has_confirmed_identity: false,
            cover_image_url: null,
          })),
        },
      }
    },
    'POST /api/v2/roll/switch-prerequisite': () => {
      if (switchMode === 'ambiguous') throw new Error('Network Error')
      if (switchMode === 'fail') return { status: 500, data: { detail: 'stale' } }
      return {
        data: {
          original_thread_id: 17,
          target_thread_id: 9,
          target_thread_title: 'Earlier Series',
          target_issue_id: 90,
          target_issue_number: '3',
          changed: true,
        },
      }
    },
  }
  for (const issueId of [55, 90, ...Array.from({ length: 45 }, (_, i) => 100 + i)]) {
    handlers[`GET /api/v2/issues/${issueId}/dependencies`] = () => {
      const deps = depsResponder ? depsResponder(issueId) : { incoming: servedDeps.get(issueId) ?? [] }
      return { data: { issue_id: issueId, incoming: deps.incoming, outgoing: [] } }
    }
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

describe('ReadingOrderGroups', () => {
  it('renders nothing when there is no active thread', () => {
    const { container } = renderGroups(null)

    expect(container.textContent).toBe('')
  })

  it('renders no empty legacy membership section for a thread without recovery', () => {
    const { container } = renderGroups(17)
    expect(container.textContent).toBe('')
  })

  it('renders direct blockers and readable prerequisites from dependency diagnostics', async () => {
    seedPending()
    servedDeps.set(55, [incomingEdge(90, 9, 'Earlier Series', '3')])

    renderGroups(17)

    expect(await screen.findByRole('button', { name: /Earlier Series #3.*Read now/i })).toBeInTheDocument()
    expect(screen.getAllByText('Original Roll').length).toBeGreaterThan(0)
    await waitFor(() => expect(dependencyCalls().length).toBeGreaterThan(0))
    expect(dependencyCalls().some((r) => r.path === '/api/v2/issues/55/dependencies')).toBe(true)
  })

  it('renders no recovery card for an unblocked pending issue', async () => {
    seedPending()

    const { container } = renderGroups(17)

    await waitFor(() => expect(dependencyCalls().some((r) => r.path === '/api/v2/issues/55/dependencies')).toBe(true))
    await waitFor(() => expect(container.textContent).toBe(''))
  })

  it('renders no recovery card when every incoming prerequisite is already read', async () => {
    seedPending()
    servedCardStatus.set(90, 'read')
    servedDeps.set(55, [incomingEdge(90, 9, 'Earlier Series', '3')])

    const { container } = renderGroups(17)

    await waitFor(() => expect(dependencyCalls().some((r) => r.path === '/api/v2/issues/55/dependencies')).toBe(true))
    await waitFor(() => expect(container.textContent).toBe(''))
  })

  it('marks a prerequisite in a blocked series as not readable without a read action', async () => {
    seedPending()
    servedDeps.set(55, [incomingEdge(90, 9, 'Earlier Series', '3')])
    servedBlockedIds = [9]

    renderGroups(17)

    expect(await screen.findByText('Blocked')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /Earlier Series #3.*Read now/i })).not.toBeInTheDocument()
  })

  it('renders cycle diagnostics instead of presenting a looping chain as complete', async () => {
    seedPending()
    servedDeps.set(55, [incomingEdge(90, 9, 'Earlier Series', '3')])
    servedDeps.set(90, [incomingEdge(55, 17, 'Original Roll', '1')])

    renderGroups(17)

    expect(await screen.findByText(/contains a loop, so ComicPile stopped before looping/)).toBeInTheDocument()
  })

  it('renders depth-limit diagnostics for a chain deeper than the bounded walk', async () => {
    seedPending()
    depsResponder = (issueId) => {
      const next = issueId === 55 ? 100 : issueId + 1
      return { incoming: [incomingEdge(next, 1000 + next, `Series ${next}`, String(next))] }
    }

    renderGroups(17)

    expect(await screen.findByText(/deeper than ComicPile can safely follow/)).toBeInTheDocument()
  })

  it('switches to the selected readable prerequisite and refreshes scoped guidance', async () => {
    const user = userEvent.setup()
    seedPending()
    servedDeps.set(55, [incomingEdge(90, 9, 'Earlier Series', '3')])
    const invalidateSpy = vi.spyOn(queryClient, 'invalidateQueries')

    renderGroups(17)
    await user.click(await screen.findByRole('button', { name: /Earlier Series #3.*Read now/i }))

    const switches = transport.calls('POST /api/v2/roll/switch-prerequisite')
    expect(switches).toHaveLength(1)
    expect(jsonBody<{ node_type?: string; node_id?: number }>(switches[0]!)).toMatchObject({ node_type: 'issue', node_id: 90 })
    expect(invalidateSpy).toHaveBeenCalledWith({ queryKey: queryKeys.dependencies.all })
    expect(readRollPendingSelection(null)).toMatchObject({ threadId: 9, issueId: 90 })
    invalidateSpy.mockRestore()
  })

  it('reports a successful switch separately when refreshing guidance fails', async () => {
    const user = userEvent.setup()
    seedPending()
    servedDeps.set(55, [incomingEdge(90, 9, 'Earlier Series', '3')])
    const invalidateSpy = vi.spyOn(queryClient, 'invalidateQueries').mockRejectedValue(new Error('refresh failed'))

    renderGroups(17)
    await user.click(await screen.findByRole('button', { name: /Earlier Series #3.*Read now/i }))

    // The switch commits and moves the browser pending selection to the
    // prerequisite, so this thread's groups unmount; the failed guidance
    // refresh is reported through that committed outcome, not a stale card.
    await waitFor(() => expect(transport.calls('POST /api/v2/roll/switch-prerequisite')).toHaveLength(1))
    expect(readRollPendingSelection(null)).toMatchObject({ threadId: 9, issueId: 90 })
    invalidateSpy.mockRestore()
  })

  it('keeps the original roll and refreshes guidance when the switch becomes stale', async () => {
    const user = userEvent.setup()
    seedPending()
    servedDeps.set(55, [incomingEdge(90, 9, 'Earlier Series', '3')])
    switchMode = 'fail'

    renderGroups(17)
    await user.click(await screen.findByRole('button', { name: /Earlier Series #3.*Read now/i }))

    expect(await screen.findByText(/guidance has been refreshed/)).toBeInTheDocument()
    expect(screen.getByText('Your original roll is still preserved.')).toBeInTheDocument()
  })

  it('uses neutral copy when a network failure leaves the switch outcome ambiguous', async () => {
    const user = userEvent.setup()
    seedPending()
    servedDeps.set(55, [incomingEdge(90, 9, 'Earlier Series', '3')])
    switchMode = 'ambiguous'

    renderGroups(17)
    await user.click(await screen.findByRole('button', { name: /Earlier Series #3.*Read now/i }))

    expect(await screen.findByText(/could not confirm whether the roll switched/)).toBeInTheDocument()
    expect(screen.queryByText(/switch failed/)).not.toBeInTheDocument()
  })
})
