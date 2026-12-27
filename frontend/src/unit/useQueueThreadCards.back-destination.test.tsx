import { render, renderHook, screen } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import type { ReactNode } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useQueueThreadCards } from '../pages/QueuePage/useQueueThreadCards'
import { PositionMenuProvider } from '../contexts/PositionMenuProvider'
import { ToastProvider } from '../contexts/ToastContext'
import { createMockThread } from './queueThreadCardTestUtils'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'

let transport: ReadingListTransport
let queryClient: QueryClient

beforeEach(() => {
  const handlers: HandlerMap = {
    'POST /api/v2/reading-boundaries': () => ({ data: { evaluator: 'enabled', threads: {} } }),
  }
  transport = installReadingListTransport(handlers)
  queryClient = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

function wrapper({ children }: { children: ReactNode }) {
  return (
    <MemoryRouter>
      <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
    </MemoryRouter>
  )
}

describe('useQueueThreadCards move-to-back destination (#7728)', () => {
  it('uses the authoritative active total, not the loaded row count', async () => {
    const user = userEvent.setup()
    const thread = createMockThread({ id: 7, title: 'Saga', queue_position: 1 })
    const actions: Parameters<typeof useQueueThreadCards>[0]['actions'] = {
      pendingMoves: {},
      draggedThreadId: null,
      dragOverThreadId: null,
      reorderError: null,
      setReorderError: vi.fn(),
      handleDragStart: () => () => {},
      handleDragOver: () => () => {},
      handleDrop: () => () => {},
      handleDragEnd: vi.fn(),
      pendingRemoveThread: null,
      removeError: null,
      isRemovePending: false,
      requestRemove: vi.fn(),
      confirmRemove: vi.fn(),
      cancelRemove: vi.fn(),
      isShuffleConfirmOpen: false,
      isShufflePending: false,
      shuffleError: null,
      requestShuffle: vi.fn(),
      confirmShuffle: vi.fn(),
      cancelShuffle: vi.fn(),
      handleMoveToFront: vi.fn(),
      handleMoveToBack: vi.fn(),
      handleReposition: vi.fn(),
      handleSnoozeToggle: vi.fn(),
    }
    // SAFETY: no modal opens while the Series actions menu is used in this test.
    const modals = {} as Parameters<typeof useQueueThreadCards>[0]['modals']
    const { result } = renderHook(
      () => useQueueThreadCards({
        actions,
        // Only one row is loaded, but the queue has 240 active series.
        activeThreads: [thread],
        activeQueueCount: 240,
        modals,
      }),
      { wrapper },
    )

    render(
      <QueryClientProvider client={queryClient}>
        <MemoryRouter>
          <ToastProvider>
            <PositionMenuProvider>
              {result.current.renderThreadCard(thread, 0)}
            </PositionMenuProvider>
          </ToastProvider>
        </MemoryRouter>
      </QueryClientProvider>,
    )
    await user.click(screen.getByRole('button', { name: 'Series actions' }))
    await user.click(await screen.findByRole('menuitem', { name: 'Move to back' }))

    expect(actions.handleMoveToBack).toHaveBeenCalledExactlyOnceWith(7, 240)
  })
})
