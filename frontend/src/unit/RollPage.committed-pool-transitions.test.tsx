/**
 * #6029 review P1: after a committed Roll Again or die command, the Roll board
 * must never show a pool mixed from a fresh and a stale read, never show the
 * passed series, and must recover through a refresh-only retry.
 *
 * Everything below the transport is real: the app QueryClient, `useRoll` and
 * `useSetDie` with the real offer client (idempotency keys, snooze cookie),
 * the scoped die-state / eligible / card hooks, the real bootstrap hook, the
 * committed-pool projection and the rendered `ThreadPool`. A fake server owns
 * the committed die, the pending winner and the pool, and each read can fail
 * independently.
 */
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ToastProvider } from '../contexts/ToastProvider'
import { useRoll, useSetDie } from '../hooks/useRoll'
import { useRollBootstrap } from '../hooks/useRollBootstrap'
import { useRollDieState, useRollEligibleIssueIds, useRollIssueCards } from '../hooks/useRollResources'
import { ThreadPool } from '../pages/RollPage/components/ThreadPool'
import { resolveRollSelectedDie } from '../pages/RollPage/selectedDie'
import {
  useCommittedRollWriteAt,
  useIsRollBootstrapCurrent,
  useRollCommittedPool,
  useRollSilentRefreshAt,
} from '../pages/RollPage/useRollCommittedPool'
import { invalidateAfterRollDieModeUpdate } from '../query/cacheEffects'
import { queryClient } from '../query/queryClient'
import { createRollApi, readRollSnoozes, writeRollSnoozes } from '../services/api-roll'
import type { RollBootstrapApi } from '../services/apiTypes'
import type { HttpClient } from '../services/httpClient'
import type { RollResourcesApi } from '../services/rollResourcesApi'
import type { RollBootstrapResponse } from '../types/rollBootstrap'
import { cast } from '../utils/cast'
import { hasProperty, isNumber, isObject } from '../utils/runtimeChecks'

const LADDER = [2, 4, 6, 8, 10, 12, 20]
const title = (id: number) => `Series ${id}`

/** Committed server state plus per-read failure switches. */
interface FakeServerState {
  die: number
  pending: number | null
  failBootstrap: boolean
  failEligible: boolean
  /** Holds the pool reads open to inspect the in-flight UI (#6107). */
  deferEligible: boolean
  releaseEligible: (() => void) | null
  deferBootstrap: boolean
  releaseBootstrap: (() => void) | null
}

function fakeServer() {
  const state: FakeServerState = {
    die: 6,
    pending: null,
    failBootstrap: false,
    failEligible: false,
    deferEligible: false,
    releaseEligible: null,
    deferBootstrap: false,
    releaseBootstrap: null,
  }
  const committedPool = (snoozed: readonly number[]) =>
    Array.from({ length: 12 }, (_, index) => index + 1)
      .filter((id) => !snoozed.includes(id))
      .slice(0, state.die)

  const post = vi.fn(async (path: string, body?: unknown) => {
    if (path === '/v2/roll/offer') {
      const browserSnoozes = isObject(body) && hasProperty(body, 'snoozed_thread_ids') && Array.isArray(body.snoozed_thread_ids)
        ? body.snoozed_thread_ids.filter(isNumber)
        : []
      const passed = state.pending
      if (passed != null) {
        state.die = LADDER[Math.min(LADDER.indexOf(state.die) + 1, LADDER.length - 1)] ?? state.die
      }
      const winner = committedPool([...browserSnoozes, ...(passed == null ? [] : [passed])])[0]
      state.pending = winner ?? null
      return {
        thread_id: winner,
        title: title(winner ?? 0),
        format: 'Comic',
        die_size: state.die,
        result: 1,
        snoozed_thread_id: passed,
      }
    }
    if (path === '/v2/roll/dice-command' && isObject(body) && hasProperty(body, 'die') && isNumber(body.die)) {
      state.die = body.die
      return { die_after: body.die }
    }
    throw new Error(`unexpected POST ${path}`)
  })
  // SAFETY: the offer client only calls `post` for Roll writes.
  const rollApi = createRollApi(cast<HttpClient>({ post }))

  const eligibleIssueIds = vi.fn(async (snoozed: readonly number[] = []) => {
    if (state.deferEligible) {
      await new Promise<void>((resolve) => {
        state.releaseEligible = resolve
      })
    }
    if (state.failEligible) throw new Error('eligible-issue-ids unavailable')
    const ids = committedPool(snoozed)
    return { die: state.die, thread_ids: ids, issue_ids: ids.map((id) => id * 100), pool_reason: 'ready' as const }
  })
  const getBootstrap = vi.fn(async (): Promise<RollBootstrapResponse> => {
    if (state.deferBootstrap) {
      await new Promise<void>((resolve) => {
        state.releaseBootstrap = resolve
      })
    }
    if (state.failBootstrap) throw new Error('bootstrap unavailable')
    // The server builds the window from the committed die and the cookie.
    const ids = committedPool(readRollSnoozes())
    return cast<RollBootstrapResponse>({
      session_id: 1,
      user_id: 1,
      pending_thread_id: state.pending,
      last_rolled_result: null,
      active_thread: null,
      roll_pool: ids.map((id) => ({ id, title: title(id), format: 'Comic', issue_id: id * 100, issue_number: '1' })),
      snoozed_threads: [],
      snoozed_count: 0,
      pool_reason: 'ready',
    })
  })

  const resources: RollResourcesApi = {
    dieState: vi.fn(async () => ({ die: state.die, ladder: LADDER, default_die: 6, last_roll: null })),
    eligibleIssueIds,
    issueCards: vi.fn(async (issueIds: readonly number[]) => ({
      items: issueIds.map((issueId) => cast<Awaited<ReturnType<RollResourcesApi['issueCards']>>['items'][number]>({
        issue_id: issueId,
        thread_id: issueId / 100,
        thread_title: title(issueId / 100),
        issue_number: '1',
      })),
    })),
  }

  const bootstrapApi: RollBootstrapApi = {
    get: getBootstrap,
    switchPrerequisite: vi.fn(),
  }
  return { state, post, rollApi, resources, bootstrapApi, eligibleIssueIds, getBootstrap }
}

function Board({ server }: { server: ReturnType<typeof fakeServer> }) {
  const bootstrap = useRollBootstrap(server.bootstrapApi)
  const dieState = useRollDieState(server.resources)
  const eligible = useRollEligibleIssueIds(readRollSnoozes(), server.resources)
  const cards = useRollIssueCards(eligible.data?.issue_ids ?? [], server.resources)
  const committedDie = resolveRollSelectedDie(dieState.data)
  const committedWriteAt = useCommittedRollWriteAt()
  const silentRefreshAt = useRollSilentRefreshAt()
  const bootstrapIsCurrent = useIsRollBootstrapCurrent(committedWriteAt)
  const committed = useRollCommittedPool({
    bootstrapPool: bootstrap.data?.roll_pool ?? [],
    bootstrapIsError: bootstrap.isError,
    bootstrapIsCurrent,
    committedWriteAt,
    silentRefreshAt,
    committedDie,
    eligible,
    cards: cards.data?.items ?? [],
    cardsPending: cards.isFetching,
  })
  const rollAgain = useRoll(server.rollApi)
  const setDie = useSetDie(server.rollApi)
  return (
    <>
      <p data-testid="die">d{committedDie}</p>
      <button type="button" onClick={() => void rollAgain.mutate()}>Roll</button>
      {[6, 8, 10].map((die) => (
        <button key={die} type="button" onClick={() => void setDie.mutate(die)}>Choose d{die}</button>
      ))}
      <ThreadPool
        pool={committed.pool}
        dieSize={committedDie}
        isRatingView={false}
        selectedThreadId={null}
        snoozedThreads={[]}
        snoozedExpanded={false}
        onThreadClick={vi.fn()}
        onUnsnooze={vi.fn()}
        onToggleSnoozed={vi.fn()}
        onShuffle={vi.fn()}
        unsnoozeIsPending={false}
        shuffleIsPending={false}
        issueCards={cards.data ?? null}
        poolStatus={committed.status}
        onRetryPool={() => void invalidateAfterRollDieModeUpdate(queryClient)}
      />
    </>
  )
}

function faces(): string[] {
  // The committed pool is observed through the candidate picker (#6045). Open
  // it lazily: the pool is async and the trigger only exists with faces.
  const trigger = screen.queryByTestId('roll-candidates-trigger')
  if (trigger != null && !trigger.hasAttribute('disabled') && !screen.queryByTestId('roll-candidates-dialog')) {
    fireEvent.click(trigger)
  }
  return screen
    .queryAllByLabelText(/^Die face \d+: Series \d+/)
    .map((face) => /Series \d+/.exec(face.getAttribute('aria-label') ?? '')?.[0] ?? '')
}

const series = (...ids: number[]) => ids.map(title)

function renderBoard(server: ReturnType<typeof fakeServer>) {
  const result = render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter>
        <ToastProvider>
          <Board server={server} />
        </ToastProvider>
      </MemoryRouter>
    </QueryClientProvider>,
  )
  return result
}

beforeEach(() => {
  queryClient.clear()
  queryClient.setDefaultOptions({ queries: { retry: false, staleTime: 30_000 } })
  globalThis.sessionStorage.clear()
  writeRollSnoozes([])
})

afterEach(() => {
  queryClient.clear()
})

describe('committed Roll pool through real Roll Again and die commands (#6029)', () => {
  it('never mixes a fresh and a stale read, never shows the passed series, and recovers by refetching reads', async () => {
    const server = fakeServer()
    renderBoard(server)
    await waitFor(() => expect(faces()).toEqual(series(1, 2, 3, 4, 5, 6)))
    expect(screen.getByTestId('die')).toHaveTextContent('d6')

    // First Roll: series 1 is the pending winner and stays in the committed pool.
    fireEvent.click(screen.getByRole('button', { name: 'Roll' }))
    await waitFor(() => expect(server.state.pending).toBe(1))
    await waitFor(() => expect(faces()).toEqual(series(1, 2, 3, 4, 5, 6)))

    // Roll Again while the bootstrap refetch fails: the fresh eligible ids win,
    // the faces bootstrap never had (7, 8, 9) are named from their cards, and the
    // passed series is gone. Never B-F with d8.
    server.state.failBootstrap = true
    fireEvent.click(screen.getByRole('button', { name: 'Roll' }))
    await waitFor(() => expect(screen.getByTestId('die')).toHaveTextContent('d8'))
    await waitFor(() => expect(faces()).toEqual(series(2, 3, 4, 5, 6, 7, 8, 9)))
    expect(readRollSnoozes()).toEqual([1])
    expect(screen.getByText('8 in play')).toBeInTheDocument()

    // Both pool reads fail after a die command: the pool is withheld, not stale.
    server.state.failEligible = true
    fireEvent.click(screen.getByRole('button', { name: 'Choose d10' }))
    await waitFor(() => expect(screen.getByTestId('roll-pool-unavailable')).toBeInTheDocument())
    expect(screen.getByTestId('die')).toHaveTextContent('d10')
    expect(faces()).toEqual([])
    expect(screen.queryByText(/in play$/)).not.toBeInTheDocument()

    // Refresh-only recovery: reads come back, no write is repeated.
    const writes = server.post.mock.calls.length
    server.state.failBootstrap = false
    server.state.failEligible = false
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Retry refresh' }))
    })
    await waitFor(() => expect(faces()).toEqual(series(2, 3, 4, 5, 6, 7, 8, 9, 10, 11)))
    expect(server.post.mock.calls.length).toBe(writes)
    expect(screen.getByText('10 in play')).toBeInTheDocument()

    // Eligible fails but bootstrap succeeds: the post-write bootstrap window
    // is shown (6 faces at d6), never the cached d10 eligible ids.
    server.state.failEligible = true
    fireEvent.click(screen.getByRole('button', { name: 'Choose d6' }))
    await waitFor(() => expect(screen.getByTestId('die')).toHaveTextContent('d6'))
    await waitFor(() => expect(faces()).toEqual(series(2, 3, 4, 5, 6, 7)))
    expect(faces()).not.toContain('Series 1')
  })

  it('keeps the committed board visible with no status while a plain roll refreshes (#6107)', async () => {
    const server = fakeServer()
    renderBoard(server)
    await waitFor(() => expect(faces()).toEqual(series(1, 2, 3, 4, 5, 6)))

    server.state.deferEligible = true
    server.state.deferBootstrap = true
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Roll' }))
    })
    await waitFor(() => {
      expect(server.eligibleIssueIds.mock.calls.length).toBeGreaterThan(1)
      expect(server.getBootstrap.mock.calls.length).toBeGreaterThan(1)
    })

    const rollPool = screen.getByLabelText('6 in play, 6 mapped results')
    expect(rollPool).toHaveAttribute('aria-busy', 'true')
    expect(within(rollPool).queryByRole('status')).not.toBeInTheDocument()
    expect(faces()).toEqual(series(1, 2, 3, 4, 5, 6))
    expect(screen.getByText('6 in play')).toBeInTheDocument()

    await act(async () => {
      server.state.deferEligible = false
      server.state.deferBootstrap = false
      server.state.releaseEligible?.()
      server.state.releaseBootstrap?.()
    })
    await waitFor(() => expect(rollPool).toHaveAttribute('aria-busy', 'false'))
    expect(faces()).toEqual(series(1, 2, 3, 4, 5, 6))
  })

  it('withholds the passed series silently while a same-die snooze refreshes (#6107)', async () => {
    const server = fakeServer()
    server.state.die = 20
    // The fake server owns 12 series; d20 is already the top of the ladder, so
    // a Roll Again here passes a series without stepping the die.
    const allFaces = series(...Array.from({ length: 12 }, (_, index) => index + 1))
    renderBoard(server)
    await waitFor(() => expect(faces()).toEqual(allFaces))

    // The first roll has no passed series. It commits a pool-preserving write.
    fireEvent.click(screen.getByRole('button', { name: 'Roll' }))
    await waitFor(() => expect(server.state.pending).toBe(1))
    await waitFor(() => expect(faces()).toEqual(allFaces))

    // Roll Again passes series 1 into the snooze cookie but cannot step past d20.
    // The die is unchanged, so an ungated snapshot would show the passed series.
    server.state.deferEligible = true
    server.state.deferBootstrap = true
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Roll' }))
    })
    await waitFor(() => {
      expect(server.eligibleIssueIds.mock.calls.length).toBeGreaterThan(1)
      expect(server.getBootstrap.mock.calls.length).toBeGreaterThan(1)
    })

    const rollPool = screen.getByLabelText('0 in play, 0 mapped results')
    expect(rollPool).toHaveAttribute('aria-busy', 'true')
    expect(within(rollPool).queryByRole('status')).not.toBeInTheDocument()
    expect(faces()).toEqual([])
    expect(screen.queryByText(/nothing to roll yet/i)).not.toBeInTheDocument()
    expect(screen.getByTestId('die')).toHaveTextContent('d20')

    await act(async () => {
      server.state.deferEligible = false
      server.state.deferBootstrap = false
      server.state.releaseEligible?.()
      server.state.releaseBootstrap?.()
    })
    await waitFor(() => expect(faces()).toEqual(series(...Array.from({ length: 11 }, (_, i) => i + 2))))
  })

  it('shows no stale faces or status while a die step refreshes (#6107)', async () => {
    const server = fakeServer()
    renderBoard(server)
    await waitFor(() => expect(faces()).toEqual(series(1, 2, 3, 4, 5, 6)))

    server.state.deferEligible = true
    server.state.deferBootstrap = true
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Choose d8' }))
    })
    await waitFor(() => {
      expect(server.eligibleIssueIds.mock.calls.length).toBeGreaterThan(1)
      expect(server.getBootstrap.mock.calls.length).toBeGreaterThan(1)
    })

    const rollPool = screen.getByLabelText('0 in play, 0 mapped results')
    expect(rollPool).toHaveAttribute('aria-busy', 'true')
    expect(within(rollPool).queryByRole('status')).not.toBeInTheDocument()
    expect(faces()).toEqual([])
    expect(screen.queryByText(/nothing to roll yet/i)).not.toBeInTheDocument()
    expect(screen.getByTestId('die')).toHaveTextContent('d8')

    await act(async () => {
      server.state.deferEligible = false
      server.state.deferBootstrap = false
      server.state.releaseEligible?.()
      server.state.releaseBootstrap?.()
    })
    await waitFor(() => expect(faces()).toEqual(series(1, 2, 3, 4, 5, 6, 7, 8)))
  })
})
