import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { PositionMenuProvider } from '../contexts/PositionMenuProvider'
import QueueIssueSheet from '../pages/QueuePage/QueueIssueSheet'
import QueueThreadCard from '../pages/QueuePage/QueueThreadCard'
import { useQueueIssueSheet } from '../pages/QueuePage/useQueueIssueSheet'
import api from '../services/api'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'
import { createMockThread } from './queueThreadCardTestUtils'

/**
 * Phone viewport through the real `useResponsive` media queries, so the
 * sheet opens in its mobile presentation without replacing the module.
 */
function usePhoneViewport(): void {
  vi.stubGlobal('matchMedia', (query: string) => ({
    matches: query.includes('max-width'),
    media: query,
    onchange: null,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
    addListener: () => undefined,
    removeListener: () => undefined,
    dispatchEvent: () => false,
  }))
}

const THREADS = [
  createMockThread({ id: 1, title: 'Before Row' }),
  createMockThread({ id: 2, title: 'Middle Row' }),
  createMockThread({ id: 3, title: 'After Row' }),
]

const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })

function Harness({ removedIds }: { removedIds: number[] }) {
  return (
    <QueryClientProvider client={queryClient}>
      <PositionMenuProvider>
        <QueueRows removedIds={removedIds} />
      </PositionMenuProvider>
    </QueryClientProvider>
  )
}

function QueueRows({ removedIds }: { removedIds: number[] }) {
  const issueSheet = useQueueIssueSheet()
  const visibleThreads = THREADS.filter((thread) => !removedIds.includes(thread.id))
  return (
    <MemoryRouter>
      <div>
        {visibleThreads.map((thread, index) => (
          <QueueThreadCard
            key={thread.id}
            thread={thread}
            index={index}
            isBlocked={false}
            blockingDependencies={[]}
            crossoverGroups={[]}
            crossoverGroupsLoading={false}
            crossoverGroupsError={false}
            isDragOver={false}
            snoozeLabel=""
            snoozeDisabled={false}
            onCardClick={vi.fn()}
            onDragStart={vi.fn()}
            onDragEnd={vi.fn()}
            onDragOver={vi.fn()}
            onDrop={vi.fn()}
            onSnooze={vi.fn()}
            onMoveToFront={vi.fn()}
            onMoveToBack={vi.fn()}
            onReposition={vi.fn()}
            onEdit={vi.fn()}
            onDependencies={vi.fn()}
            onDelete={vi.fn()}
            onOpenIssueSheet={issueSheet.openIssueSheet}
          />
        ))}
        {issueSheet.sheet && (
          <QueueIssueSheet
            isOpen
            threadId={issueSheet.sheet.threadId}
            threadTitle={issueSheet.sheet.threadTitle}
            issuesRemaining={issueSheet.sheet.issuesRemaining}
            onMigrate={issueSheet.sheet.onMigrate}
            onClose={issueSheet.closeIssueSheet}
            returnFocusRef={issueSheet.returnFocusRef}
          />
        )}
      </div>
    </MemoryRouter>
  )
}

function anchorFor(threadId: number): HTMLElement {
  const anchor = document.querySelector<HTMLElement>(`[data-scroll-anchor="thread-${threadId}"]`)
  if (anchor == null) throw new Error(`missing scroll anchor for thread ${threadId}`)
  return anchor
}

function stubAnchorTop(threadId: number, top: number): void {
  // Dynamic stub: like a real rect, the anchor moves up as the page scroller
  // advances, so the settle loop converges instead of drifting.
  // SAFETY: the sheet close path reads only `top` from this rect, which the stub supplies.
  vi.spyOn(anchorFor(threadId), 'getBoundingClientRect').mockImplementation(
    () => ({ top: top - (document.getElementById('root')?.scrollTop ?? 0) }) as DOMRect,
  )
}

function readRateButton(threadId: number): HTMLElement {
  return within(anchorFor(threadId)).getByRole('button', { name: 'Read & Rate' })
}

describe('page-owned Queue sheet neighbour restore (#6666)', () => {
  let frames: FrameRequestCallback[]
  let root: HTMLDivElement

  const originalAdapter = api.defaults.adapter
  let ledger: NetworkLedger

  beforeEach(() => {
    usePhoneViewport()
    // The sheet's real issue panel reads through the app transport. Each
    // series answers with no unread issue: this suite covers focus and
    // scroll, not the panel's contents.
    ledger = installNetworkLedger(api, {
      handlers: Object.fromEntries(
        THREADS.map(thread => [`GET /api/v2/threads/${thread.id}/issues`, () => ({ data: { issues: [] } })]),
      ),
    })
    vi.spyOn(window.history, 'pushState')
    vi.spyOn(window.history, 'back').mockImplementation(() => {})
    frames = []
    vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => {
      frames.push(cb)
      return frames.length
    })
    vi.stubGlobal('cancelAnimationFrame', () => undefined)
    root = document.createElement('div')
    root.id = 'root'
    document.body.appendChild(root)
  })

  afterEach(() => {
    api.defaults.adapter = originalAdapter
    queryClient.clear()
    vi.unstubAllGlobals()
    vi.restoreAllMocks()
    root.remove()
  })

  async function flushFrames(): Promise<void> {
    await act(async () => {
      let guard = 0
      while (frames.length > 0 && guard < 60) {
        guard += 1
        frames.shift()?.(0)
      }
    })
  }

  it('restores focus and scroll to the following neighbour when a repair removes the opened row', async () => {
    const user = userEvent.setup()
    const { rerender } = render(<Harness removedIds={[]} />)
    stubAnchorTop(2, 120)
    stubAnchorTop(3, 300)

    await user.click(readRateButton(2))
    expect(screen.getByTestId('queue-issue-sheet')).toBeInTheDocument()
    // The sheet opened on the middle row's series: its real issue panel asked for that series.
    expect(ledger.requests().map(request => request.path)).toContain('/api/v2/threads/2/issues')
    expect(ledger.requests().length).toBeGreaterThan(0)

    // The covered repair lands: the middle row leaves the filtered list
    // while the page-owned sheet stays open and closable.
    rerender(<Harness removedIds={[2]} />)
    expect(document.querySelector('[data-scroll-anchor="thread-2"]')).toBeNull()
    expect(screen.getByTestId('queue-issue-sheet')).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Close modal' }))
    await flushFrames()

    expect(screen.queryByTestId('queue-issue-sheet')).not.toBeInTheDocument()
    expect(readRateButton(3)).toHaveFocus()
    // Neighbour placed at the origin row's captured offset: 0 + 300 - 120.
    expect(root.scrollTop).toBe(180)
  })

  it('falls back to the preceding neighbour when the following row is also gone', async () => {
    const user = userEvent.setup()
    const { rerender } = render(<Harness removedIds={[]} />)
    stubAnchorTop(2, 120)
    stubAnchorTop(1, 240)

    await user.click(readRateButton(2))
    expect(screen.getByTestId('queue-issue-sheet')).toBeInTheDocument()

    rerender(<Harness removedIds={[2, 3]} />)
    await user.click(screen.getByRole('button', { name: 'Close modal' }))
    await flushFrames()

    expect(readRateButton(1)).toHaveFocus()
    expect(root.scrollTop).toBe(120)
  })

  it('keeps the #6643 origin restore when the opened row survives', async () => {
    const user = userEvent.setup()
    render(<Harness removedIds={[]} />)
    const opener = readRateButton(2)

    await user.click(opener)
    await user.click(screen.getByRole('button', { name: 'Close modal' }))
    await flushFrames()

    expect(screen.queryByTestId('queue-issue-sheet')).not.toBeInTheDocument()
    expect(opener).toHaveFocus()
    expect(root.scrollTop).toBe(0)
  })
})
