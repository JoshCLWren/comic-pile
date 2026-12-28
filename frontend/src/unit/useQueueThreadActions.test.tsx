import { act, renderHook, waitFor } from '../test/renderWithQueryClient'
import { cleanup } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReactNode } from 'react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'

import { useQueueThreadActions } from '../pages/QueuePage/useQueueThreadActions'
import type { UseQueueThreadActionsDeps } from '../pages/QueuePage/useQueueThreadActions'
import { useMoveToPosition } from '../hooks/useQueue'
import { readRollPendingSelection } from '../state/rollPendingSelection'
import { queryClient as sharedQueryClient } from '../query/queryClient'
import type { ThreadListItem } from '../types'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'

let transport: ReadingListTransport

const toastSpy = vi.fn()

function mutationStubs() {
  return {
    mutate: vi.fn().mockResolvedValue(undefined),
    isPending: false,
    isError: false,
    retryRefresh: vi.fn().mockResolvedValue(true),
    refreshError: null,
    hasRefreshError: false,
  }
}

function makeThread(overrides: Partial<ThreadListItem>): ThreadListItem {
  return {
    id: 1,
    title: 'Saga',
    status: 'active',
    queue_position: 1,
    issues_remaining: 1,
    total_issues: null,
    is_blocked: false,
    blocking_reasons: [],
    last_activity_at: null,
    notes: null,
    manual_creator_credits: [],
    tags: [],
    created_at: '2024-01-01T00:00:00Z',
    ...overrides,
  }
}

// Injectable seams passed through the real `useQueueThreadActions` second
// argument — no module mocking of the hooks or API services.
function buildDeps(overrides: Partial<UseQueueThreadActionsDeps> = {}): UseQueueThreadActionsDeps {
  return {
    moveToFrontHook: () => mutationStubs(),
    moveToBackHook: () => mutationStubs(),
    moveToPositionHook: () => mutationStubs(),
    shuffleHook: () => mutationStubs(),
    reroll: vi.fn().mockResolvedValue({ thread_id: 5, title: 'Next Comic' }),
    toastHook: () => ({ showToast: toastSpy, removeToast: vi.fn(), toasts: [] }),
    ...overrides,
  }
}


const queryClient = new QueryClient({
  defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
})

function wrapper({ children }: { children: ReactNode }) {
  return (
    <MemoryRouter>
      <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
    </MemoryRouter>
  )
}

beforeEach(() => {
  transport = installReadingListTransport({
    'POST /api/v2/roll/unsnooze': () => ({ data: {} }),
  })
  vi.clearAllMocks()
  sharedQueryClient.clear()
  globalThis.document.cookie = 'comicpile_roll_snoozes=; expires=Thu, 01 Jan 1970 00:00:00 GMT'
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  cleanup()
  transport.restore()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
  expect(unhandled).toEqual([])
})

describe('useQueueThreadActions', () => {
  it('persists drag state across start, over, drop, and end', () => {
    const { result } = renderHook(
      () =>
        useQueueThreadActions(
          {
            restoreSeriesActionsFocus: vi.fn(),
          },
          buildDeps(),
        ),
      { wrapper },
    )

    // SAFETY: the drag-start handler reads only the stubbed dataTransfer members
    act(() => result.current.handleDragStart(1)({ dataTransfer: { effectAllowed: '', setData: vi.fn() } } as never))
    expect(result.current.draggedThreadId).toBe(1)

    // SAFETY: the drag handler reads only the stubbed preventDefault member
    act(() => result.current.handleDragOver(2)({ preventDefault: vi.fn() } as never))
    expect(result.current.dragOverThreadId).toBe(2)

    act(() => result.current.handleDragEnd())
    expect(result.current.draggedThreadId).toBeNull()
    expect(result.current.dragOverThreadId).toBeNull()
  })

  it('moves to position using the target thread queue position', async () => {
    const movePosition = { mutate: vi.fn().mockResolvedValue(undefined), isPending: false, isError: false }
    const { result } = renderHook(
      () =>
        useQueueThreadActions(
          {
            restoreSeriesActionsFocus: vi.fn(),
          },
          buildDeps({ moveToPositionHook: () => movePosition }),
        ),
      { wrapper },
    )

    // SAFETY: the drag-start handler reads only the stubbed dataTransfer members
    act(() => result.current.handleDragStart(1)({ dataTransfer: { effectAllowed: '', setData: vi.fn() } } as never))
    act(() => result.current.handleDrop(2, [makeThread({ id: 1, queue_position: 5 }), makeThread({ id: 2, queue_position: 2 })])(
      // SAFETY: the drag handler reads only the stubbed preventDefault member
      { preventDefault: vi.fn() } as never,
    ))

    await waitFor(() => expect(movePosition.mutate).toHaveBeenCalledWith({ id: 1, position: 2 }))
  })

  it('sends a dragged row to the target position through the real move PATCH (#7827)', async () => {
    const moveToPositionApi = vi.fn().mockResolvedValue(undefined)
    const { result } = renderHook(
      () =>
        useQueueThreadActions(
          {
            restoreSeriesActionsFocus: vi.fn(),
          },
          buildDeps({
            // The real mutation with only its queue API substituted, so the
            // PATCH URL, body and cache path stay production code.
            moveToPositionHook: () => useMoveToPosition({ api: { moveToPosition: moveToPositionApi } }),
          }),
        ),
      { wrapper },
    )

    // SAFETY: the drag-start handler reads only the stubbed dataTransfer members
    act(() => result.current.handleDragStart(1)({ dataTransfer: { effectAllowed: '', setData: vi.fn() } } as never))
    // SAFETY: the drag handler reads only the stubbed preventDefault member
    act(() => result.current.handleDrop(2, [makeThread({ id: 1, queue_position: 5 }), makeThread({ id: 2, queue_position: 2 })])(
      { preventDefault: vi.fn() } as never,
    ))

    await waitFor(() => expect(moveToPositionApi).toHaveBeenCalledWith(1, 2))
  })

  it('reports move-to-position failures as a reorder error without crashing', async () => {
    const movePosition = { mutate: vi.fn().mockRejectedValue(new Error('reorder failed')), isPending: false, isError: false }
    const { result } = renderHook(
      () =>
        useQueueThreadActions(
          {
            restoreSeriesActionsFocus: vi.fn(),
          },
          buildDeps({ moveToPositionHook: () => movePosition }),
        ),
      { wrapper },
    )

    // SAFETY: the drag-start handler reads only the stubbed dataTransfer members
    act(() => result.current.handleDragStart(1)({ dataTransfer: { effectAllowed: '', setData: vi.fn() } } as never))
    act(() =>
      result.current.handleDrop(2, [makeThread({ id: 1, queue_position: 5 }), makeThread({ id: 2, queue_position: 2 })])(
        // SAFETY: the drag handler reads only the stubbed preventDefault member
        { preventDefault: vi.fn() } as never,
      ),
    )

    await waitFor(() => expect(result.current.reorderError).toBe('reorder failed'))
  })

  it('routes Queue snooze to the native Rust reroll and unsnooze is client-side only (#4589)', async () => {
    const reroll = vi.fn().mockResolvedValue({ thread_id: 5, title: 'Next Comic' })
    const { result } = renderHook(
      () =>
        useQueueThreadActions(
          { restoreSeriesActionsFocus: vi.fn() },
          buildDeps({ reroll }),
        ),
      { wrapper },
    )

    await result.current.handleSnoozeToggle(makeThread({ id: 4, title: 'Pending Comic' }), false)
    expect(reroll).toHaveBeenCalledExactlyOnceWith(4)
    expect(toastSpy).toHaveBeenCalledWith(
      'Snoozed "Pending Comic" and rolled "Next Comic". Open Roll to read it.',
      'success',
    )

    // Unsnooze clears the browser cookie and dismisses the server snooze
    // without rolling again.
    await result.current.handleSnoozeToggle(makeThread({ id: 4 }), true)
    expect(reroll).toHaveBeenCalledTimes(1)
    expect(transport.calls('POST /api/v2/roll/unsnooze')).toHaveLength(1)
  })

  it('rerolls from Queue through the native offer path (#4589)', async () => {
    const reroll = vi.fn().mockResolvedValue({ thread_id: 5, title: 'Next Comic' })
    const { result } = renderHook(
      () =>
        useQueueThreadActions(
          { restoreSeriesActionsFocus: vi.fn() },
          buildDeps({ reroll }),
        ),
      { wrapper },
    )

    await result.current.handleSnoozeToggle(makeThread({ id: 4 }), false)

    expect(reroll).toHaveBeenCalledExactlyOnceWith(4)
  })

  it('writes the Queue snooze replacement into the browser-owned Roll pending selection (#6555)', async () => {
    localStorage.clear()
    const reroll = vi.fn().mockResolvedValue({ thread_id: 5, title: 'Next Comic' })
    const { result } = renderHook(
      () =>
        useQueueThreadActions(
          { restoreSeriesActionsFocus: vi.fn() },
          buildDeps({ reroll }),
        ),
      { wrapper },
    )

    await result.current.handleSnoozeToggle(makeThread({ id: 4, title: 'Pending Comic' }), false)

    expect(readRollPendingSelection(null)).toMatchObject({ threadId: 5, title: 'Next Comic' })
  })

  it('exposes a shuffle failure for the open confirmation instead of a hidden toast', async () => {
    const { result } = renderHook(
      () =>
        useQueueThreadActions(
          {
            restoreSeriesActionsFocus: vi.fn(),
          },
          buildDeps({
            shuffleHook: () => ({ mutate: vi.fn().mockRejectedValue(new Error('shuffle failed')), isPending: false, isError: false }),
          }),
        ),
      { wrapper },
    )

    act(() => result.current.requestShuffle())
    await act(() => result.current.confirmShuffle())
    // The dialog stays open, so the failure must be dialog state; the shared
    // toast paints below the modal layer and is invisible on mobile.
    expect(result.current.shuffleError).toBe('Failed to shuffle My Comics. Please try again.')
    expect(toastSpy).not.toHaveBeenCalled()
    expect(result.current.isShuffleConfirmOpen).toBe(true)
  })

  it('clears the shuffle failure when the confirmation reopens', async () => {
    const { result } = renderHook(
      () =>
        useQueueThreadActions(
          {
            restoreSeriesActionsFocus: vi.fn(),
          },
          buildDeps({
            shuffleHook: () => ({ mutate: vi.fn().mockRejectedValue(new Error('shuffle failed')), isPending: false, isError: false }),
          }),
        ),
      { wrapper },
    )

    act(() => result.current.requestShuffle())
    await act(() => result.current.confirmShuffle())
    expect(result.current.shuffleError).not.toBeNull()

    act(() => result.current.cancelShuffle())
    expect(result.current.shuffleError).toBeNull()

    act(() => result.current.requestShuffle())
    expect(result.current.isShuffleConfirmOpen).toBe(true)
    expect(result.current.shuffleError).toBeNull()
  })

  it('gates the queue shuffle behind a confirmation that cancels without mutating', async () => {
    const shuffle = { mutate: vi.fn().mockResolvedValue(undefined), isPending: false, isError: false }
    const { result } = renderHook(
      () =>
        useQueueThreadActions(
          {
            restoreSeriesActionsFocus: vi.fn(),
          },
          buildDeps({ shuffleHook: () => shuffle }),
        ),
      { wrapper },
    )

    act(() => result.current.requestShuffle())
    expect(result.current.isShuffleConfirmOpen).toBe(true)
    expect(shuffle.mutate).not.toHaveBeenCalled()

    act(() => result.current.cancelShuffle())
    expect(result.current.isShuffleConfirmOpen).toBe(false)
    expect(shuffle.mutate).not.toHaveBeenCalled()

    act(() => result.current.requestShuffle())
    await act(() => result.current.confirmShuffle())
    expect(shuffle.mutate).toHaveBeenCalledTimes(1)
    expect(result.current.isShuffleConfirmOpen).toBe(false)
  })

  it('shows the destination and Moving state while a move to front is pending, then clears it (#7728)', async () => {
    let resolveMove: () => void = () => undefined
    const moveFront = {
      mutate: vi.fn().mockReturnValue(new Promise<void>((resolve) => { resolveMove = resolve })),
      isPending: false,
      isError: false,
    }
    const { result } = renderHook(
      () =>
        useQueueThreadActions(
          {
            restoreSeriesActionsFocus: vi.fn(),
          },
          buildDeps({ moveToFrontHook: () => moveFront }),
        ),
      { wrapper },
    )

    let pending: Promise<void> | void
    act(() => {
      pending = result.current.handleMoveToFront(2)
    })
    expect(result.current.pendingMoves[2]).toBe(1)

    await act(async () => {
      resolveMove()
      await pending
    })
    expect(result.current.pendingMoves[2]).toBeUndefined()
  })

  it('clears the optimistic move and shows a toast when a move to front fails (#7728)', async () => {
    const moveFront = { mutate: vi.fn().mockRejectedValue(new Error('nope')), isPending: false, isError: false }
    const { result } = renderHook(
      () =>
        useQueueThreadActions(
          {
            restoreSeriesActionsFocus: vi.fn(),
          },
          buildDeps({ moveToFrontHook: () => moveFront }),
        ),
      { wrapper },
    )

    await act(async () => {
      await result.current.handleMoveToFront(2)
    })
    expect(result.current.pendingMoves[2]).toBeUndefined()
    expect(toastSpy).toHaveBeenCalledWith('Failed to move series to front. Please try again.', 'error')
  })

  it('keeps the newest move marker when an older move of the same series settles (#7728)', async () => {
    let resolveFirst: () => void = () => undefined
    let resolveSecond: () => void = () => undefined
    const mutate = vi.fn()
      .mockReturnValueOnce(new Promise<void>((resolve) => { resolveFirst = resolve }))
      .mockReturnValueOnce(new Promise<void>((resolve) => { resolveSecond = resolve }))
    const { result } = renderHook(
      () =>
        useQueueThreadActions(
          {
            restoreSeriesActionsFocus: vi.fn(),
          },
          buildDeps({ moveToPositionHook: () => ({ mutate, isPending: false, isError: false }) }),
        ),
      { wrapper },
    )

    let first: Promise<void> | void
    let second: Promise<void> | void
    act(() => {
      first = result.current.handleReposition(2, 5, 10)
    })
    act(() => {
      second = result.current.handleReposition(2, 1, 10)
    })
    expect(result.current.pendingMoves[2]).toBe(1)

    await act(async () => {
      resolveFirst()
      await first
    })
    // The older move's settle must not clear the newer move's marker.
    expect(result.current.pendingMoves[2]).toBe(1)

    await act(async () => {
      resolveSecond()
      await second
    })
    expect(result.current.pendingMoves[2]).toBeUndefined()
  })

  it('validates reposition bounds before calling the mutation', async () => {
    const movePosition = { mutate: vi.fn().mockResolvedValue(undefined), isPending: false, isError: false }
    const { result } = renderHook(
      () =>
        useQueueThreadActions(
          {
            restoreSeriesActionsFocus: vi.fn(),
          },
          buildDeps({ moveToPositionHook: () => movePosition }),
        ),
      { wrapper },
    )

    await result.current.handleReposition(1, 0, 2)
    await result.current.handleReposition(1, 3, 2)
    expect(movePosition.mutate).not.toHaveBeenCalled()
    expect(toastSpy).toHaveBeenCalled()
  })

})
