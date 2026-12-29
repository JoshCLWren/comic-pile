import { act, cleanup, fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { useState } from 'react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import QueueThreadCard from '../pages/QueuePage/QueueThreadCard'
import { useQueueThreadActions } from '../pages/QueuePage/useQueueThreadActions'
import { PositionMenuProvider } from '../contexts/PositionMenuProvider'
import { ToastProvider } from '../contexts/ToastProvider'
import type { RecordedRequest } from '../test/network-budget/requestLedger'
import type { ThreadListItem } from '../types'
import { cast } from '../utils/cast'
import { createMockThread } from './queueThreadCardTestUtils'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'

/*
 * #7827 acceptance: "Drag to reorder, the position menu and long lists still
 * work with expanded rows." Rows grow in place when expanded, so the drag
 * surface, the row menu and a long list all have to keep working while a row
 * is open. This suite mounts the real `QueueThreadCard` and position menu
 * against a recorded queue transport. The harness wires the real row-action
 * hook for drag state and focus restore, and substitutes only the page-level
 * reorder seam (the hook's move callback) so the suite controls when each
 * PATCH settles. Row rendering, drag state, the toggle and the menu are the
 * production components.
 */

/** Rows the harness renders: enough to count as a long My Comics list. */
const LONG_LIST_LENGTH = 60

const threads: ThreadListItem[] = Array.from({ length: LONG_LIST_LENGTH }, (_, index) =>
  createMockThread({
    id: index + 1,
    title: `Series ${index + 1}`,
    queue_position: index + 1,
    notes: `Notes for Series ${index + 1}`,
    series_metadata: { year: 2020, volume: 'Vol. 1', publisher: 'Fixture Press' },
  }),
)

let transport: ReadingListTransport
let moveRequests: Array<{ threadId: number; position: number }>

function createDataTransfer(): DataTransfer {
  // SAFETY: DataTransfer is a browser DOM interface; the stub satisfies the
  // members the drag handlers touch.
  return {
    dropEffect: 'move',
    effectAllowed: 'move',
    files: cast<FileList>(Object.freeze([])),
    items: cast<DataTransferItemList>({ length: 0, add: () => {}, clear: () => {} }),
    types: [],
    clearData: vi.fn(),
    getData: vi.fn(),
    setData: vi.fn(),
    setDragImage: vi.fn(),
  } as DataTransfer
}

function Harness() {
  const actions = useQueueThreadActions({ restoreSeriesActionsFocus: () => {} })
  // The Queue list owns expansion, as `useQueueThreadCards` does; rows start
  // collapsed and each toggle changes only its own row (#7827).
  const [expandedThreadIds, setExpandedThreadIds] = useState<Set<number>>(() => new Set())
  return (
    <div data-testid="queue-harness">
      {threads.map((thread, index) => {
        const isDragOver = actions.dragOverThreadId === thread.id
        return (
          <QueueThreadCard
            key={thread.id}
            thread={thread}
            index={index}
            isBlocked={false}
            blockingDependencies={[]}
            isDragOver={isDragOver}
            snoozeLabel="Snooze"
            snoozeDisabled={false}
            optimisticPosition={actions.pendingMoves[thread.id]}
            isMoving={actions.pendingMoves[thread.id] != null}
            onCardClick={() => {}}
            onDragStart={actions.handleDragStart(thread.id)}
            onDragEnd={actions.handleDragEnd}
            onDragOver={actions.handleDragOver(thread.id)}
            onDrop={actions.handleDrop(thread.id, threads)}
            onSnooze={() => {}}
            onMoveToFront={() => void actions.handleMoveToFront(thread.id)}
            onMoveToBack={() => void actions.handleMoveToBack(thread.id, threads.length)}
            onReposition={() => {}}
            onEdit={() => {}}
            onDependencies={() => {}}
            expanded={expandedThreadIds.has(thread.id)}
            onToggleExpanded={() => {
              setExpandedThreadIds((previous) => {
                const next = new Set(previous)
                if (next.has(thread.id)) next.delete(thread.id)
                else next.add(thread.id)
                return next
              })
            }}
          />
        )
      })}
    </div>
  )
}

function renderQueue() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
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

function rowFor(title: string): HTMLElement {
  const row = screen
    .getAllByTestId('queue-thread-item')
    .find((node) => within(node).queryByRole('button', { name: `Show details for ${title}` }) != null
      || within(node).queryByRole('button', { name: `Hide details for ${title}` }) != null)
  if (!row) throw new Error(`No Queue row for ${title}`)
  return row
}

async function expand(title: string) {
  fireEvent.click(await screen.findByRole('button', { name: `Show details for ${title}` }))
}

beforeEach(() => {
  moveRequests = []
  transport = installReadingListTransport({
    'POST /api/v2/reading-boundaries': () => ({ data: { evaluator: 'enabled', threads: {} } }),
    // Every row's move is recorded, not only the tested one, so no queue write
    // leaves the transport unaccounted for.
    ...Object.fromEntries(threads.map((thread) => [
      `PATCH /api/v2/queue-entries/${thread.id}`,
      (request: RecordedRequest) => {
        // SAFETY: this test's transport receives the app's move payload, a
        // JSON object with a numeric destination `position`.
        const body = JSON.parse(request.body ?? '{}') as { position: number }
        moveRequests.push({ threadId: thread.id, position: body.position })
        return { data: { thread_id: thread.id, position: body.position, ordering_version: 2 } }
      },
    ])),
  })
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  cleanup()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

describe('Reorder and row menu with expanded rows (#7827)', () => {
  it('drags an expanded row onto another row and sends its new position', async () => {
    renderQueue()
    await expand('Series 1')
    const draggedRow = rowFor('Series 1')
    expect(within(draggedRow).getByTestId('queue-thread-details')).toBeVisible()

    const handle = within(draggedRow).getByRole('button', { name: 'Drag to reorder' })
    const target = rowFor('Series 4')
    fireEvent.dragStart(handle, { dataTransfer: createDataTransfer() })
    expect(within(target).queryByTestId('queue-thread-drag-over')).not.toBeInTheDocument()
    fireEvent.dragOver(target, { dataTransfer: createDataTransfer() })
    // The drop target marks itself while the dragged row is open elsewhere.
    expect(within(target).getByTestId('queue-thread-drag-over')).toBeInTheDocument()
    expect(within(draggedRow).getByTestId('queue-thread-details')).toBeVisible()

    fireEvent.drop(target, { dataTransfer: createDataTransfer() })

    await waitFor(() => expect(moveRequests).toEqual([{ threadId: 1, position: 4 }]))
  })

  it('opens the position menu on an expanded row and moves it to the front', async () => {
    const user = userEvent.setup()
    renderQueue()
    await expand('Series 2')
    const expandedRow = rowFor('Series 2')

    await user.click(within(expandedRow).getByRole('button', { name: 'Series actions' }))
    const reposition = await screen.findByRole('menuitem', { name: 'Reposition series' })
    expect(reposition).toBeVisible()
    expect(screen.getByRole('menuitem', { name: 'Move to front' })).toBeVisible()
    expect(screen.getByRole('menuitem', { name: 'Move to back' })).toBeVisible()

    await user.click(screen.getByRole('menuitem', { name: 'Move to front' }))
    // The expanded row's menu wrote its real move to position 1.
    await waitFor(() => expect(moveRequests).toEqual([{ threadId: 2, position: 1 }]))
    expect(within(expandedRow).getByTestId('queue-thread-details')).toBeVisible()
  })

  it('toggles every row of a long list and keeps each expansion independent', async () => {
    renderQueue()
    const rows = screen.getAllByTestId('queue-thread-item')
    expect(rows).toHaveLength(LONG_LIST_LENGTH)

    // Expand the first and the last row through a single batched update so the
    // long list pays one render for both.
    const firstToggle = await screen.findByRole('button', { name: 'Show details for Series 1' })
    const lastToggle = await screen.findByRole('button', { name: `Show details for Series ${LONG_LIST_LENGTH}` })
    act(() => {
      fireEvent.click(firstToggle)
      fireEvent.click(lastToggle)
    })

    for (const title of ['Series 1', `Series ${LONG_LIST_LENGTH}`]) {
      const row = rowFor(title)
      expect(within(row).getByTestId('queue-thread-details')).toBeVisible()
      expect(within(row).getByText(`Notes for ${title}`)).toBeVisible()
    }
    // Every other row of the long list stays collapsed.
    const collapsed = screen
      .getAllByTestId('queue-thread-item')
      .filter((node) => within(node).queryByTestId('queue-thread-details') == null)
    expect(collapsed).toHaveLength(LONG_LIST_LENGTH - 2)
    for (const row of collapsed) {
      expect(within(row).getByRole('button', { name: /^Show details for / })).toHaveAttribute('aria-expanded', 'false')
    }

    // Collapsing the first row leaves the last row's details untouched.
    fireEvent.click(within(rowFor('Series 1')).getByRole('button', { name: 'Hide details for Series 1' }))
    expect(within(rowFor('Series 1')).queryByTestId('queue-thread-details')).not.toBeInTheDocument()
    expect(within(rowFor(`Series ${LONG_LIST_LENGTH}`)).getByTestId('queue-thread-details')).toBeVisible()
  })
})
