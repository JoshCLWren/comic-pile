/**
 * #6029 review P1: after a committed Roll Again or die command, the Roll board
 * must never show a pool mixed from a fresh and a stale read, never show the
 * passed series, and must recover through a refresh-only retry.
 *
 * Everything below the transport is real: the app QueryClient, `useRoll` and
 * `useSetDie` with the real offer client (idempotency keys, snooze cookie),
 * the scoped die-state / eligible / card hooks, the committed-pool projection
 * and the rendered `ThreadPool`. A fake server owns the committed die, the
 * pending winner and the pool, and each read can fail independently.
 */
import { act, fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import { QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ToastProvider } from '../contexts/ToastProvider'
import { useRoll, useSetDie } from '../hooks/useRoll'
import { useRollDieState, useRollEligibleIssueIds, useRollIssueCards } from '../hooks/useRollResources'
import { ThreadPool } from '../pages/RollPage/components/ThreadPool'
import { resolveRollSelectedDie } from '../pages/RollPage/selectedDie'
import {
  useCommittedRollWriteAt,
  useRollCommittedPool,
  useRollSilentRefreshAt,
} from '../pages/RollPage/useRollCommittedPool'
import { invalidateAfterRollDieModeUpdate } from '../query/rollCacheEffects'
import { queryClient } from '../query/queryClient'
import { createRollApi, readRollSnoozes, writeRollSnoozes } from '../services/api-roll'
import type { HttpClient } from '../services/httpClient'
import type { EligibleIssueIdsResponse, RollResourcesApi } from '../services/rollResourcesApi'
import { cast } from '../utils/cast'
import { hasProperty, isNumber, isObject } from '../utils/runtimeChecks'

const LADDER = [2, 4, 6, 8, 10, 12, 20]
const title = (id: number) => `Series ${id}`

/** Mirror the server's bounded face plan for these comic ids. */
function facePlan(die: number, threadIds: readonly number[], issueIds: readonly number[]) {
  const faces: EligibleIssueIdsResponse['face_plan']['faces'] = threadIds.map((threadId, index) => ({
    number: index + 1,
    kind: 'comic' as const,
    thread_id: threadId,
    issue_id: issueIds[index],
  }))
  if (threadIds.length >= 2) {
    for (let number = threadIds.length + 1; number <= die; number += 1) {
      faces.push({ number, kind: 'roll_again' })
    }
  }
  return {
    die,
    comic_count: threadIds.length,
    requires_roll: threadIds.length >= 2,
    resolving_faces: threadIds.map((_, index) => index + 1),
    faces,
  }
}

/** Committed server state plus per-read failure switches. */
interface FakeServerState {
  die: number
  pending: number | null
  failEligible: boolean
  /** Holds the pool read open to inspect the in-flight UI (#6107). */
  deferEligible: boolean
  releaseEligible: (() => void) | null
}

function fakeServer() {
  const state: FakeServerState = {
    die: 6,
    pending: null,
    failEligible: false,
    deferEligible: false,
    releaseEligible: null,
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
    const issueIds = ids.map((id) => id * 100)
    return { die: state.die, thread_ids: ids, issue_ids: issueIds, pool_reason: 'ready' as const, graph_status: 'ok' as const, face_plan: facePlan(state.die, ids, issueIds) }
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
    switchPrerequisite: vi.fn(),
    readNext: vi.fn(),
  }
  return { state, post, rollApi, resources, eligibleIssueIds }
}

function Board({ server }: { server: ReturnType<typeof fakeServer> }) {
  const dieState = useRollDieState(server.resources)
  const eligible = useRollEligibleIssueIds(server.resources)
  const cards = useRollIssueCards(eligible.data?.issue_ids ?? [], server.resources)
  const committedDie = resolveRollSelectedDie(dieState.data)
  const committedWriteAt = useCommittedRollWriteAt()
  const silentRefreshAt = useRollSilentRefreshAt()
  const committed = useRollCommittedPool({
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
      <button
        type="button"
        disabled={committed.status === 'updating' && committed.pool.length === 0}
        // The page reads the pool once, after the result shows (#7511).
        onClick={() => void rollAgain.mutate().then(() => rollAgain.refreshPoolAfterResult())}
      >
        Roll
      </button>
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
        unsnoozeIsPending={false}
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

    // Roll Again: the fresh eligible ids win, the faces the old window never
    // had (7, 8, 9) are named from their cards, and the passed series is gone.
    fireEvent.click(screen.getByRole('button', { name: 'Roll' }))
    await waitFor(() => expect(screen.getByTestId('die')).toHaveTextContent('d8'))
    await waitFor(() => expect(faces()).toEqual(series(2, 3, 4, 5, 6, 7, 8, 9)))
    expect(readRollSnoozes()).toEqual([1])
    expect(screen.getByText('8 comics in this roll')).toBeInTheDocument()

    // The pool read fails after a die command: the pool is withheld, not stale.
    server.state.failEligible = true
    fireEvent.click(screen.getByRole('button', { name: 'Choose d10' }))
    await waitFor(() => expect(screen.getByTestId('roll-pool-unavailable')).toBeInTheDocument())
    expect(screen.getByTestId('die')).toHaveTextContent('d10')
    expect(faces()).toEqual([])
    expect(screen.queryByText(/comics? in this roll$/)).not.toBeInTheDocument()

    // Refresh-only recovery: reads come back, no write is repeated.
    const writes = server.post.mock.calls.length
    server.state.failEligible = false
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Retry refresh' }))
    })
    await waitFor(() => expect(faces()).toEqual(series(2, 3, 4, 5, 6, 7, 8, 9, 10, 11)))
    expect(server.post.mock.calls.length).toBe(writes)
    expect(screen.getByText('10 comics in this roll')).toBeInTheDocument()
  })

  it('keeps the committed board visible with no status while a plain roll refreshes (#6107)', async () => {
    const server = fakeServer()
    renderBoard(server)
    await waitFor(() => expect(faces()).toEqual(series(1, 2, 3, 4, 5, 6)))

    server.state.deferEligible = true
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Roll' }))
    })
    await waitFor(() => {
      expect(server.eligibleIssueIds.mock.calls.length).toBeGreaterThan(1)
    })

    const rollPool = screen.getByLabelText('6 in play, 6 matched results')
    expect(rollPool).toHaveAttribute('aria-busy', 'true')
    expect(within(rollPool).queryByRole('status')).not.toBeInTheDocument()
    expect(faces()).toEqual(series(1, 2, 3, 4, 5, 6))
    expect(screen.getByText('6 comics in this roll')).toBeInTheDocument()
    // #7247: a delayed refresh must not disable the Roll action while the
    // retained pool still has faces.
    expect(screen.getByRole('button', { name: 'Roll' })).not.toBeDisabled()

    await act(async () => {
      server.state.deferEligible = false
      server.state.releaseEligible?.()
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
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Roll' }))
    })
    await waitFor(() => {
      expect(server.eligibleIssueIds.mock.calls.length).toBeGreaterThan(1)
    })

    const rollPool = screen.getByLabelText('0 in play, 0 matched results')
    expect(rollPool).toHaveAttribute('aria-busy', 'true')
    expect(within(rollPool).queryByRole('status')).not.toBeInTheDocument()
    expect(faces()).toEqual([])
    expect(screen.queryByText(/nothing to roll yet/i)).not.toBeInTheDocument()
    expect(screen.getByTestId('die')).toHaveTextContent('d20')

    await act(async () => {
      server.state.deferEligible = false
      server.state.releaseEligible?.()
    })
    await waitFor(() => expect(faces()).toEqual(series(...Array.from({ length: 11 }, (_, i) => i + 2))))
  })

  it('shows no stale faces or status while a die step refreshes (#6107)', async () => {
    const server = fakeServer()
    renderBoard(server)
    await waitFor(() => expect(faces()).toEqual(series(1, 2, 3, 4, 5, 6)))

    server.state.deferEligible = true
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Choose d8' }))
    })
    await waitFor(() => {
      expect(server.eligibleIssueIds.mock.calls.length).toBeGreaterThan(1)
    })

    const rollPool = screen.getByLabelText('0 in play, 0 matched results')
    expect(rollPool).toHaveAttribute('aria-busy', 'true')
    expect(within(rollPool).queryByRole('status')).not.toBeInTheDocument()
    expect(faces()).toEqual([])
    expect(screen.queryByText(/nothing to roll yet/i)).not.toBeInTheDocument()
    expect(screen.getByTestId('die')).toHaveTextContent('d8')

    await act(async () => {
      server.state.deferEligible = false
      server.state.releaseEligible?.()
    })
    await waitFor(() => expect(faces()).toEqual(series(1, 2, 3, 4, 5, 6, 7, 8)))
  })
})
