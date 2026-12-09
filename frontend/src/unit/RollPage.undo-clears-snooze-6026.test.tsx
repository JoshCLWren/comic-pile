/**
 * #6026: an undone rating must clear the Snoozed shelf and the d20 offset
 * badge as part of the post-undo refresh, not only after a page reload.
 *
 * The snoozed shelf derives from the browser cookie and the last-read strip
 * from the seeded last-read cache, so the assertions prove the rendered
 * correction comes from the undo handler's local effects (cookie removal +
 * last-read clear) rather than from a lucky refetch.
 */
import { useState } from 'react'
import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ToastProvider } from '../contexts/ToastProvider'
import { useRollLastRead } from '../hooks/useRollLastRead'
import { LastReadStrip } from '../pages/RollPage/components/LastReadStrip'
import { RollHeader } from '../pages/RollPage/components/RollHeader'
import { ThreadPool } from '../pages/RollPage/components/ThreadPool'
import { useRollPageHandlers } from '../pages/RollPage/useRollPageHandlers'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import { readRollSnoozes, writeRollSnoozes } from '../services/api-roll'

const snoozedThread = { id: 42, title: 'Daredevil' }
const pool = Array.from({ length: 20 }, (_, index) => ({
  id: index + 1,
  title: `Series ${index + 1}`,
}))

const seededLastReadRate = {
  id: 42,
  title: 'Daredevil',
  roll_reconciliation: {
    last_read: {
      issue_id: 168,
      issue_number: '168',
      read_at: '2026-12-01T09:28:00Z',
      thread_id: 42,
      thread_title: 'Daredevil',
    },
  },
}

function Harness() {
  const [, setTick] = useState(0)
  const { handleUndoRating } = useRollPageHandlers({
    // SAFETY: this regression only exercises the undo handler's cache effects.
    state: {} as never,
    undoSessionId: 7,
    rating: {
      lastRated: { title: 'Daredevil', issueNumber: '168', rating: 3.5, threadId: 42 },
      enterRatingView: vi.fn(),
      // Mirrors the real page: clearing the post-rate notice re-renders with
      // the corrected cookie-derived snooze shelf.
      clearLastRated: () => setTick((tick) => tick + 1),
    },
    refetchUndoSnapshots: vi.fn().mockResolvedValue({
      data: { snapshots: [{ id: 5, description: 'Rated' }] },
    }),
    undo: { mutate: vi.fn().mockResolvedValue(undefined) },
    queryClient,
    showToast: vi.fn(),
  })

  const snoozedThreads = readRollSnoozes().map((id) => (id === snoozedThread.id ? snoozedThread : { id, title: `Series ${id}` }))
  const lastRead = useRollLastRead(null)

  return (
    <>
      <button type="button" onClick={() => void handleUndoRating()}>
        Undo rating
      </button>
      {lastRead ? (
        <LastReadStrip
          view={lastRead}
          onDismiss={vi.fn()}
          onRollAgain={vi.fn()}
          onUndo={vi.fn()}
          canUndo
        />
      ) : null}
      <RollHeader
        currentDie={20}
        dieSize={20}
        snoozedThreads={snoozedThreads}
        pool={pool}
        isRatingView={false}
        setDiePending={false}
        onSetDie={() => true}
        onOpenOverride={vi.fn()}
        onOpenDieModal={vi.fn()}
        dieState={null}
      />
      <ThreadPool
        pool={pool}
        dieSize={20}
        isRatingView={false}
        selectedThreadId={null}
        snoozedThreads={snoozedThreads}
        snoozedCount={snoozedThreads.length}
        snoozedExpanded
        onThreadClick={vi.fn()}
        onUnsnooze={vi.fn()}
        onToggleSnoozed={vi.fn()}
        onShuffle={vi.fn()}
        unsnoozeIsPending={false}
        shuffleIsPending={false}
        browserSnoozedThreadIds={readRollSnoozes()}
      />
    </>
  )
}

describe('Roll undo clears snooze display without reload (#6026)', () => {
  beforeEach(() => {
    writeRollSnoozes([42])
    queryClient.setQueryData(queryKeys.roll.lastRead(), seededLastReadRate)
  })
  afterEach(() => {
    writeRollSnoozes([])
    queryClient.clear()
  })

  it('removes the Snoozed shelf and offset badge before the refresh settles', async () => {
    const user = userEvent.setup()
    render(
      <QueryClientProvider client={queryClient}>
        <MemoryRouter>
          <ToastProvider>
            <Harness />
          </ToastProvider>
        </MemoryRouter>
      </QueryClientProvider>,
    )

    expect(screen.getByText('Snoozed (1)')).toBeInTheDocument()
    expect(screen.getByText('offset active')).toBeInTheDocument()
    expect(screen.getByTestId('last-read-strip')).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Undo rating' }))

    await waitFor(() => {
      expect(screen.queryByText('Snoozed (1)')).not.toBeInTheDocument()
      expect(screen.queryByText('offset active')).not.toBeInTheDocument()
      expect(screen.queryByTestId('last-read-strip')).not.toBeInTheDocument()
    })
    expect(readRollSnoozes()).toEqual([])
  })
})
