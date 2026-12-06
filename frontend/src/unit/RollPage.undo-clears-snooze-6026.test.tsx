/**
 * #6026: an undone rating must clear the Snoozed shelf and the d20 offset badge
 * as part of the post-undo refresh, not only after a page reload.
 *
 * The bootstrap projection is seeded with the snoozed series and then its next
 * read is held open, so the assertions prove the rendered correction comes from
 * the undo cache effect rather than from a lucky refetch.
 */
import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ToastProvider } from '../contexts/ToastProvider'
import { useRollBootstrap } from '../hooks/useRollBootstrap'
import { useRollLastRead } from '../hooks/useRollLastRead'
import { LastReadStrip } from '../pages/RollPage/components/LastReadStrip'
import { RollHeader } from '../pages/RollPage/components/RollHeader'
import { ThreadPool } from '../pages/RollPage/components/ThreadPool'
import { useRollPageHandlers } from '../pages/RollPage/useRollPageHandlers'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import { readRollSnoozes, writeRollSnoozes } from '../services/api-roll'
import type { RollBootstrapApi } from '../services/apiTypes'
import type { RollBootstrapResponse } from '../types/rollBootstrap'

const snoozedThread = { id: 42, title: 'Daredevil' }
const pool = Array.from({ length: 20 }, (_, index) => ({
  id: index + 1,
  title: `Series ${index + 1}`,
}))

const bootstrapState: RollBootstrapResponse = {
  session_id: 7,
  user_id: 1,
  pending_thread_id: null,
  last_rolled_result: null,
  session_mode: {
    active_bandwidth: null,
    predicted_bandwidth: null,
    bandwidth_confidence: null,
    bandwidth_source: null,
    bandwidth_version: null,
    active_intent: null,
    predicted_intent: null,
    intent_confidence: null,
    intent_source: null,
    intent_version: null,
    session_mode_correction_guidance: null,
  },
  active_thread: null,
  roll_pool: pool,
  snoozed_threads: [snoozedThread],
  snoozed_count: 1,
  snoozed_thread_ids: [42],
  last_read: {
    issue_id: 168,
    issue_number: '168',
    read_at: '2026-12-01T09:28:00Z',
    thread_id: 42,
    thread_title: 'Daredevil',
  },
}

function deferredBootstrapApi(): RollBootstrapApi {
  return {
    // The post-undo refresh never settles, so any visible correction has to
    // come from the optimistic undo projection rather than the network.
    get: () => new Promise<RollBootstrapResponse>(() => {}),
    switchPrerequisite: vi.fn(),
  }
}

function Harness({ bootstrapApi }: { bootstrapApi: RollBootstrapApi }) {
  const { data } = useRollBootstrap(bootstrapApi)
  const { handleUndoRating } = useRollPageHandlers({
    // SAFETY: this regression only exercises the undo handler's cache effects.
    state: {} as never,
    bootstrap: data,
    rating: {
      lastRated: { title: 'Daredevil', issueNumber: '168', rating: 3.5, threadId: 42 },
      enterRatingView: vi.fn(),
      clearLastRated: vi.fn(),
    },
    refetchBootstrap: vi.fn(),
    refetchUndoSnapshots: vi.fn().mockResolvedValue({
      data: { snapshots: [{ id: 5, description: 'Rated' }] },
    }),
    undo: { mutate: vi.fn().mockResolvedValue(undefined) },
    queryClient,
    showToast: vi.fn(),
  })

  if (!data) return null
  const snoozedThreads = data.snoozed_threads ?? []
  const lastRead = useRollLastRead(data.last_read ?? null)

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
        bootstrap={data}
        currentDie={20}
        dieSize={20}
        snoozedThreads={snoozedThreads}
        pool={data.roll_pool}
        isRatingView={false}
        setDiePending={false}
        onSetDie={() => true}
        onOpenOverride={vi.fn()}
        onOpenDieModal={vi.fn()}
        dieState={null}
      />
      <ThreadPool
        pool={data.roll_pool}
        dieSize={20}
        isRatingView={false}
        selectedThreadId={null}
        snoozedThreads={snoozedThreads}
        snoozedCount={data.snoozed_count}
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
    queryClient.setQueryData(queryKeys.roll.bootstrap(), bootstrapState)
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
            <Harness bootstrapApi={deferredBootstrapApi()} />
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
