/**
 * #6029 review P1: the real RollPage after a committed Roll Again whose
 * scoped pool refetch fails. The page must stay on Roll (no Session Error),
 * keep the committed winner in the rating view (a stale read must not reopen
 * the passed series), show exactly B-I after dismissing, withhold the pool when
 * the read fails, and recover through a refresh-only retry.
 *
 * The Roll writes (useRoll, useSetDie, useResetDice,
 * useUnsnooze) and the scoped die/eligible/card hooks are the real
 * implementations over a fake server; unrelated surfaces stay mocked.
 */
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import RollPage from '../pages/RollPage'
import {
  useRollDieState,
  useRollEligibleIssueIds,
  useRollIssueCards,
} from '../hooks/useRollResources'
import { useBugReportRestore } from '../contexts/useBugReportRestore'
import { ToastProvider } from '../contexts/ToastProvider'
import {
  useResetDice,
  useRoll,
  useSetDie,
  useUnsnooze,
} from '../hooks/useRoll'
import { useSnooze } from '../hooks/useSnooze'
import { useMoveToBack, useMoveToFront, useShuffleQueue } from '../hooks/useQueue'
import { useRate } from '../hooks'
import { createRollApi, readRollSnoozes, writeRollSnoozes } from '../services/api-roll'
import type { HttpClient } from '../services/httpClient'
import type { EligibleIssueIdsResponse, RollResourcesApi } from '../services/rollResourcesApi'
import { hasProperty, isNumber, isObject } from '../utils/runtimeChecks'
import { cast } from '../utils/cast'
import { readRollPendingSelection } from '../state/rollPendingSelection'

vi.mock('react-router-dom', async () => {
  const actual = await vi.importActual('react-router-dom')
  return { ...actual, useNavigate: () => vi.fn() }
})

vi.mock('../components/LazyDice3D', () => ({
  default: ({ sides }: { sides: number }) => <div data-testid="lazy-dice" data-sides={sides} />,
}))

vi.mock('../components/GlossaryLink', () => ({
  default: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}))

vi.mock('../hooks/useRollResources', () => ({
  useRollDieState: vi.fn(),
  useRollEligibleIssueIds: vi.fn(),
  useRollIssueCards: vi.fn(),
}))
vi.mock('../contexts/useBugReportRestore', () => ({ useBugReportRestore: vi.fn() }))
vi.mock('../hooks/useRoll', () => ({
  useUnsnooze: vi.fn(),
  useSetDie: vi.fn(),
  useResetDice: vi.fn(),
  useRoll: vi.fn(),
}))
vi.mock('../hooks/useSnooze', () => ({ useSnooze: vi.fn() }))
vi.mock('../hooks/useQueue', () => ({
  useMoveToFront: vi.fn(),
  useMoveToBack: vi.fn(),
  useShuffleQueue: vi.fn(),
  useActiveSeriesCount: () => null,
}))
vi.mock('../hooks', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../hooks')>()
  return { ...actual, useRate: vi.fn() }
})
vi.mock('../services/api-reading-orders', () => ({
  readingOrdersApi: { getForThread: vi.fn().mockResolvedValue({ reading_orders: [] }) },
}))
vi.mock('../services/api-threads', () => ({
  threadsApi: {
    list: vi.fn().mockResolvedValue({ threads: [], next_page_token: null }),
  },
}))
vi.mock('../services/api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../services/api')>()
  return {
    ...actual,
    threadsApi: {
      list: vi.fn().mockResolvedValue({ threads: [], next_page_token: null }),
    },
    dependenciesApi: {
      getBlockingInfo: vi.fn().mockResolvedValue({ blocking_reasons: [] }),
      getConnectedThreads: vi.fn().mockResolvedValue({ connected_threads: [] }),
    },
  }
})

// SAFETY: vi.mocked returns a typed mock whose mockReturnValue surface matches the hook; cast preserves the mock call API.
// SAFETY: Same mock-shape widening for the scoped resource hooks; safe because the test only reads their return objects.
const mockedUseRollEligibleIssueIds = cast<ReturnType<typeof vi.fn>>(vi.mocked(useRollEligibleIssueIds))
const mockedUseRollIssueCards = cast<ReturnType<typeof vi.fn>>(vi.mocked(useRollIssueCards))
const mockedUseRollDieState = cast<ReturnType<typeof vi.fn>>(vi.mocked(useRollDieState))
// SAFETY: Same mock-shape widening for the restore hook; safe because the test only reads the mocked return object.
const mockedUseBugReportRestore = cast<ReturnType<typeof vi.fn>>(vi.mocked(useBugReportRestore))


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
  /** Committed roll events; the native die-state reports the newest as `last_roll`. */
  rolls: number
  lastRollThread: number | null
  failEligible: boolean
}

function threadView(id: number) {
  return {
    thread_id: id,
    id,
    title: title(id),
    issues_remaining: 3,
    queue_position: id,
    total_issues: 3,
    reading_progress: '0%',
    issue_id: id * 100,
    issue_number: '1',
    next_issue_id: id * 100,
    next_issue_number: '1',
  }
}

function fakeServer() {
  const state: FakeServerState = { die: 6, pending: null, rolls: 0, lastRollThread: null, failEligible: false }
  const committedPool = (snoozed: readonly number[]) =>
    Array.from({ length: 12 }, (_, index) => index + 1)
      .filter((id) => !snoozed.includes(id))
      .slice(0, state.die)

  const post = vi.fn(async (path: string, body?: unknown) => {
    if (path === '/v2/roll/offer') {
      const browserSnoozes = isObject(body) && hasProperty(body, 'snoozed_thread_ids') && Array.isArray(body.snoozed_thread_ids)
        ? body.snoozed_thread_ids.filter(isNumber)
        : []
      // Like the server (#4340): only a Roll Again that names the stored
      // offer snoozes it; an unnamed Roll is fresh.
      const named = isObject(body) && hasProperty(body, 'expected_pending_thread_id') && isNumber(body.expected_pending_thread_id)
        ? body.expected_pending_thread_id
        : null
      const passed = named != null && named === state.pending ? state.pending : null
      if (passed != null) {
        state.die = LADDER[Math.min(LADDER.indexOf(state.die) + 1, LADDER.length - 1)] ?? state.die
      }
      const winner = committedPool([...browserSnoozes, ...(passed == null ? [] : [passed])])[0] ?? 0
      state.pending = winner
      state.rolls += 1
      state.lastRollThread = winner
      return { ...threadView(winner), die_size: state.die, result: 1, offset: 0, snoozed_count: passed == null ? 0 : 1, snoozed_thread_id: passed }
    }
    if (path === '/v2/roll/dice-command' && isObject(body) && hasProperty(body, 'die') && isNumber(body.die)) {
      state.die = body.die
      return { die_after: body.die }
    }
    throw new Error(`unexpected POST ${path}`)
  })
  // SAFETY: the Roll write client only calls `post`.
  const rollApi = createRollApi(cast<HttpClient>({ post }))

  const resources: RollResourcesApi = {
    dieState: vi.fn(async () => ({
      die: state.die,
      ladder: LADDER,
      default_die: 6,
      last_roll: state.lastRollThread == null
        ? null
        : {
            thread_id: state.lastRollThread,
            issue_id: state.lastRollThread * 100,
            issue_number: '1',
            result: 1,
            die: state.die,
            rolled_at: `2026-12-11T10:00:${String(state.rolls).padStart(2, '0')}.000Z`,
          },
    })),
    eligibleIssueIds: vi.fn(async (snoozed: readonly number[] = []) => {
      if (state.failEligible) throw new Error('eligible-issue-ids unavailable')
      const ids = committedPool(snoozed)
      const issueIds = ids.map((id) => id * 100)
      return { die: state.die, thread_ids: ids, issue_ids: issueIds, pool_reason: 'ready' as const, graph_status: 'ok' as const, face_plan: facePlan(state.die, ids, issueIds) }
    }),
    issueCards: vi.fn(async (issueIds: readonly number[]) => ({
      items: issueIds.map((issueId) => cast<Awaited<ReturnType<RollResourcesApi['issueCards']>>['items'][number]>({
        issue_id: issueId,
        thread_id: issueId / 100,
        thread_title: title(issueId / 100),
        issue_number: '1',
      })),
    })),
    switchPrerequisite: vi.fn(),
  }

  return { state, post, rollApi, resources }
}

function faces(): string[] {
  const trigger = screen.queryByTestId('roll-candidates-trigger')
  if (trigger != null && !trigger.hasAttribute('disabled') && !screen.queryByTestId('roll-candidates-dialog')) {
    fireEvent.click(trigger)
  }
  return screen
    .queryAllByLabelText(/^Die face \d+: Series \d+/)
    .map((face) => /Series \d+/.exec(face.getAttribute('aria-label') ?? '')?.[0] ?? '')
}

const series = (...ids: number[]) => ids.map(title)

function renderRollPage() {
  return render(
    <ToastProvider>
      <RollPage />
    </ToastProvider>,
  )
}

let server: ReturnType<typeof fakeServer>

beforeEach(async () => {
  vi.clearAllMocks()
  globalThis.sessionStorage.clear()
  localStorage.clear()
  writeRollSnoozes([])
  server = fakeServer()
  const realRoll = await vi.importActual<typeof import('../hooks/useRoll')>('../hooks/useRoll')
  const realResources = await vi.importActual<typeof import('../hooks/useRollResources')>('../hooks/useRollResources')
  vi.mocked(useRoll).mockImplementation(() => realRoll.useRoll(server.rollApi))
  vi.mocked(useSetDie).mockImplementation(() => realRoll.useSetDie(server.rollApi))
  vi.mocked(useResetDice).mockImplementation(() => realRoll.useResetDice(server.rollApi))
  vi.mocked(useUnsnooze).mockImplementation(() => realRoll.useUnsnooze(server.rollApi))
    mockedUseRollDieState.mockImplementation(() => realResources.useRollDieState(server.resources))
  mockedUseRollEligibleIssueIds.mockImplementation((snoozed?: readonly number[]) =>
    realResources.useRollEligibleIssueIds(snoozed, server.resources),
  )
  mockedUseRollIssueCards.mockImplementation((ids: readonly number[]) =>
    realResources.useRollIssueCards(ids, server.resources),
  )
  mockedUseBugReportRestore.mockReturnValue({
    setRestoreAction: vi.fn(),
    clearRestoreAction: vi.fn(),
    restoreLastView: vi.fn(),
  })
  // SAFETY: Test stubs for the unrelated mutation hooks; only isPending/mutate are read.
  vi.mocked(useSnooze).mockReturnValue(cast<ReturnType<typeof useSnooze>>({ mutate: vi.fn(), isPending: false }))
  vi.mocked(useMoveToFront).mockReturnValue(cast<ReturnType<typeof useMoveToFront>>({ mutate: vi.fn(), isPending: false }))
  vi.mocked(useMoveToBack).mockReturnValue(cast<ReturnType<typeof useMoveToBack>>({ mutate: vi.fn(), isPending: false }))
  vi.mocked(useShuffleQueue).mockReturnValue(cast<ReturnType<typeof useShuffleQueue>>({ mutate: vi.fn(), isPending: false }))
  vi.mocked(useRate).mockReturnValue(cast<ReturnType<typeof useRate>>({ mutate: vi.fn(), isPending: false }))
})

describe('RollPage through a committed Roll Again with failing reads (#6029)', () => {
  it('reconciles a lost reroll response without reopening the passed series', async () => {
    renderRollPage()
    await waitFor(() => expect(faces()).toEqual(series(1, 2, 3, 4, 5, 6)))

    fireEvent.click(screen.getByRole('button', { name: 'Roll the dice' }))
    await waitFor(() => expect(screen.getByTestId('reroll-offer')).toBeInTheDocument(), { timeout: 4000 })
    expect(server.state.pending).toBe(1)

    // The server committed d8/series 2, but the client received no offer
    // response. Reconciliation must restore the cookie and committed view.
    server.state.die = 8
    server.state.pending = 2
    server.state.rolls += 1
    server.state.lastRollThread = 2
    const timeout = Object.assign(new Error('timeout of 10000ms exceeded'), {
      code: 'ECONNABORTED',
    })
    server.rollApi.roll = vi.fn().mockRejectedValue(timeout)

    fireEvent.click(screen.getByTestId('reroll-offer'))
    await waitFor(() => expect(screen.getByTestId('comic-header-title')).toHaveTextContent('Series 2'))
    expect(readRollSnoozes()).toEqual([1])
    expect(screen.getByTestId('comic-roll-result')).toHaveTextContent('d8')

    fireEvent.click(screen.getByTestId('cancel-roll'))
    await waitFor(() => expect(faces()).toEqual(series(2, 3, 4, 5, 6, 7, 8, 9)))
    expect(screen.getByText('8 in play')).toBeInTheDocument()
    expect(faces()).not.toContain('Series 1')
  })

  it('keeps the committed winner, shows exact B-I, withholds a pool it cannot vouch for and recovers', async () => {
    renderRollPage()
    await waitFor(() => expect(faces()).toEqual(series(1, 2, 3, 4, 5, 6)))

    // Roll: series 1 is the pending winner.
    fireEvent.click(screen.getByRole('button', { name: 'Roll the dice' }))
    await waitFor(() => expect(screen.getByTestId('reroll-offer')).toBeInTheDocument(), { timeout: 4000 })
    expect(server.state.pending).toBe(1)

    // Roll Again commits d8 with series 2 as the winner, but the pool refetch
    // fails. The page stays on Roll and keeps series 2: the stale read still
    // names series 1 pending and must not reopen it.
    fireEvent.click(screen.getByTestId('reroll-offer'))
    await waitFor(() => expect(server.state.pending).toBe(2))
    await waitFor(() => expect(readRollSnoozes()).toEqual([1]))
    await waitFor(() => expect(screen.getAllByText('Series 2').length).toBeGreaterThan(0))
    expect(screen.queryByText('Session Error')).not.toBeInTheDocument()
    await new Promise((resolve) => setTimeout(resolve, 50))
    expect(screen.queryAllByText('Series 1')).toHaveLength(0)
    expect(screen.getByTestId('reroll-offer')).toBeInTheDocument()

    // Dismiss returns to the board: exactly B-I at d8, never B-F or series 1.
    fireEvent.click(screen.getByTestId('cancel-roll'))
    await waitFor(() => expect(faces()).toEqual(series(2, 3, 4, 5, 6, 7, 8, 9)))
    expect(screen.getByText('8 in play')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: /^current die d8$/i })).toBeInTheDocument()
    expect(screen.queryByText('Session Error')).not.toBeInTheDocument()
    // Cancel is a local browser-selection clear (#6493): it left the rating
    // view with no write and no follow-up refresh report, even though the
    // pool read is failing. The stale server pointer is harmless (#4340).
    expect(server.post.mock.calls.filter(([path]) => path !== '/v2/roll/offer')).toHaveLength(0)
    expect(screen.queryByText(/Roll cancelled, but the page did not refresh/)).not.toBeInTheDocument()

    // A die tap does not reopen the cancelled series: the browser selection
    // is cleared, so neither the die tap nor pending hydration resurrects it.
    expect(readRollPendingSelection(1)).toBeNull()

    // Both reads fail after a die command: the pool is withheld, not stale.
    server.state.failEligible = true
    fireEvent.click(screen.getByRole('button', { name: /^current die d8$/i }))
    fireEvent.click(await screen.findByRole('menuitemradio', { name: 'd10' }))
    await waitFor(() => expect(screen.getByTestId('roll-pool-unavailable')).toBeInTheDocument())
    expect(faces()).toEqual([])
    expect(screen.queryByText('Session Error')).not.toBeInTheDocument()

    // Refresh-only recovery: no write is repeated.
    const writes = server.post.mock.calls.length
    server.state.failEligible = false
    fireEvent.click(within(screen.getByTestId('roll-pool-unavailable')).getByRole('button', { name: 'Retry refresh' }))
    await waitFor(() => expect(faces()).toEqual(series(2, 3, 4, 5, 6, 7, 8, 9, 10, 11)))
    expect(screen.getByText('10 in play')).toBeInTheDocument()
    expect(server.post.mock.calls.length).toBe(writes)
  })

  it('surfaces an unmatched authoritative landing on the idle board', async () => {
    renderRollPage()
    await waitFor(() => expect(faces()).toEqual(series(1, 2, 3, 4, 5, 6)))

    // Thread/issue 999 match no displayed face, while result 3 addresses a real
    // one. The fail-safe must refuse the numeric position and the board must
    // say so: Rate never opens, so a rating-only channel would be silent.
    server.rollApi.roll = vi.fn().mockResolvedValue({
      ...threadView(999),
      die_size: 6,
      result: 3,
      offset: 0,
      snoozed_count: 0,
    })

    fireEvent.click(screen.getByRole('button', { name: 'Roll the dice' }))

    await waitFor(() => expect(screen.getByTestId('roll-error-notice')).toHaveTextContent(
      'The roll result could not be matched to a die face. Please roll again.',
    ))
    expect(screen.queryByTestId('reroll-offer')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Roll the dice' })).toBeInTheDocument()
  })
})
