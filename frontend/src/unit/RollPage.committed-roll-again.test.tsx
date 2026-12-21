import { affinityInsufficientHistory } from './affinityFixtures'
/**
 * #6029 review P1: the real RollPage after a committed Roll Again whose
 * scoped pool refetch fails. The page must stay on Roll (no Session Error),
 * keep the committed winner in the rating view (a stale read must not reopen
 * the passed series), show exactly B-I after dismissing, withhold the pool when
 * the read fails, and recover through a refresh-only retry.
 *
 * Everything below the transport is real: the app QueryClient, `useRoll` and
 * `useSetDie` through the real offer client (idempotency keys, snooze cookie),
 * the scoped die-state / eligible / card reads, the committed-pool projection
 * and the rendered `ThreadPool`. The transport double owns a fake server
 * (committed die, pending winner and pool), each read can fail independently,
 * and an offer can be answered with a lost-response timeout or an unmatched
 * landing.
 */
import { act, fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import RollPage from '../pages/RollPage'
import { ToastProvider } from '../contexts/ToastProvider'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { readRollSnoozes, writeRollSnoozes } from '../services/api-roll'
import type { EligibleIssueIdsResponse } from '../services/rollResourcesApi'
import { readRollPendingSelection } from '../state/rollPendingSelection'
import { SPIN_DURATION_MS } from '../components/diceMotion'
import { ROLL_SETTLE_TIMEOUT_MS } from '../pages/RollPage/useRollActions'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'

/** A commanded landing settles on the renderer spin clock (SPIN_DURATION_MS),
 * backed by the ROLL_SETTLE_TIMEOUT_MS fallback; bound both production clocks. */
const SETTLE_SEQUENCE_TIMEOUT_MS = SPIN_DURATION_MS + ROLL_SETTLE_TIMEOUT_MS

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

/** Committed server state plus per-read failure switches. */
interface FakeServerState {
  die: number
  pending: number | null
  /** Committed roll events; the native die-state reports the newest as `last_roll`. */
  rolls: number
  lastRollThread: number | null
  failEligible: boolean
}

let serverState: FakeServerState
type OfferMode = 'normal' | 'timeout' | 'unmatched999'
let offerMode: OfferMode
let transport: ReadingListTransport

function committedPool(snoozed: readonly number[]) {
  return Array.from({ length: 12 }, (_, index) => index + 1)
    .filter((id) => !snoozed.includes(id))
    .slice(0, serverState.die)
}

/** Roll write requests (offers and die commands) recorded at the transport. */
function rollWrites(): string[] {
  return transport.ledger.requests()
    .filter((request) => request.method === 'POST' && request.path.startsWith('/api/v2/roll/'))
    .map((request) => request.path)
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
    <MemoryRouter>
      <ToastProvider>
        <BugReportRestoreProvider>
          <RollPage />
        </BugReportRestoreProvider>
      </ToastProvider>
    </MemoryRouter>,
  )
}

function ratingViewHandlers(issueId: number, threadId: number): HandlerMap {
  return {
    [`GET /api/v2/issues/${issueId}/affinity`]: () => ({ data: affinityInsufficientHistory(issueId) }),
    [`GET /api/v2/issues/${issueId}/reader-context`]: () => ({ data: null }),
    [`GET /api/v2/issues/${issueId}/comicvine`]: () => ({ data: null }),
    [`GET /api/v2/tags/effective/issues/${issueId}`]: () => ({
      data: { target_type: 'issue', target_id: issueId, direct_tags: [], effective_tags: [] },
    }),
    [`GET /api/v2/comicvine/issues/${issueId}/identity`]: () => ({
      data: {
        issue_id: issueId,
        thread_id: threadId,
        thread_title: title(threadId),
        has_confirmed_identity: false,
        comicvine_issue_id: null,
        confirmed_mappings: [],
        candidate_mappings: [],
        has_unresolved: false,
      },
    }),
  }
}

/** Drain promise continuations instead of sleeping (#7152) so a late stale repaint would land before the asserts. */
async function drainSettledWork(rounds = 10): Promise<void> {
  for (let round = 0; round < rounds; round += 1) {
    await act(async () => {
      await Promise.resolve()
    })
  }
}

beforeEach(() => {
  globalThis.sessionStorage.clear()
  localStorage.clear()
  writeRollSnoozes([])
  serverState = { die: 6, pending: null, rolls: 0, lastRollThread: null, failEligible: false }
  offerMode = 'normal'
  const handlers: HandlerMap = {
    'GET /api/v2/roll/die-state': () => ({
      data: {
        die: serverState.die,
        ladder: LADDER,
        default_die: 6,
        last_roll: serverState.lastRollThread == null
          ? null
          : {
              thread_id: serverState.lastRollThread,
              issue_id: serverState.lastRollThread * 100,
              issue_number: '1',
              result: 1,
              die: serverState.die,
              rolled_at: `2026-12-11T10:00:${String(serverState.rolls).padStart(2, '0')}.000Z`,
            },
      },
    }),
    'GET /api/v2/roll/eligible-issue-ids': (request) => {
      if (serverState.failEligible) return { status: 500, data: { detail: 'eligible-issue-ids unavailable' } }
      const snoozed = (request.query.snoozed?.[0] ?? '').split(',').filter(Boolean).map(Number)
      const ids = committedPool(snoozed)
      const issueIds = ids.map((id) => id * 100)
      return {
        data: {
          die: serverState.die,
          thread_ids: ids,
          issue_ids: issueIds,
          pool_reason: 'ready',
          graph_status: 'ok',
          face_plan: facePlan(serverState.die, ids, issueIds),
        },
      }
    },
    'POST /api/v2/issues/cards': (request) => {
      const body = jsonBody<{ issue_ids: number[] }>(request)
      return {
        data: {
          items: body.issue_ids.map((issueId) => ({
            issue_id: issueId,
            thread_id: issueId / 100,
            thread_title: title(issueId / 100),
            issue_number: '1',
          })),
        },
      }
    },
    'POST /api/v2/roll/offer': (request) => {
      if (offerMode === 'timeout') {
        // The response was lost after the server committed; the test has
        // already advanced the committed state past this offer.
        throw Object.assign(new Error('timeout of 10000ms exceeded'), { code: 'ECONNABORTED' })
      }
      if (offerMode === 'unmatched999') {
        return { data: { ...threadView(999), die_size: 6, result: 3, offset: 0, snoozed_count: 0 } }
      }
      const body = jsonBody<{ snoozed_thread_ids?: number[]; expected_pending_thread_id?: number | null }>(request)
      const browserSnoozes = body.snoozed_thread_ids ?? []
      // Like the server (#4340): only a Roll Again that names the stored
      // offer snoozes it; an unnamed Roll is fresh.
      const named = body.expected_pending_thread_id ?? null
      const passed = named != null && named === serverState.pending ? serverState.pending : null
      if (passed != null) {
        serverState.die = LADDER[Math.min(LADDER.indexOf(serverState.die) + 1, LADDER.length - 1)] ?? serverState.die
      }
      const winner = committedPool([...browserSnoozes, ...(passed == null ? [] : [passed])])[0] ?? 0
      serverState.pending = winner
      serverState.rolls += 1
      serverState.lastRollThread = winner
      return {
        data: {
          ...threadView(winner),
          die_size: serverState.die,
          result: 1,
          offset: 0,
          snoozed_count: passed == null ? 0 : 1,
          snoozed_thread_id: passed,
        },
      }
    },
    'POST /api/v2/roll/dice-command': (request) => {
      const body = jsonBody<{ die: number }>(request)
      serverState.die = body.die
      return { data: { die_after: body.die } }
    },
    'GET /api/v2/roll/tagFilters': () => ({
      data: { active: false, include_tags: [], exclude_tags: [], include_mode: 'any' },
    }),
    'GET /api/v2/reading-graph': () => ({
      data: {
        status: 'ok',
        cycles: [],
        cyclic_issue_ids: [],
        affected_lists: [],
        affected_threads: [],
        repairs: [],
        unresolved_reference_count: 0,
        frontier_audit: null,
      },
    }),
    'GET /api/v2/threads': () => ({
      data: {
        threads: Array.from({ length: 12 }, (_, index) => ({ id: index + 1, title: title(index + 1), status: 'active' })),
        next_page_token: null,
        total_count: 12,
        active_count: 12,
        filtered_count: 12,
      },
    }),
    'POST /api/v2/threads:batchGet': (request) => {
      const body = jsonBody<{ thread_ids: number[] }>(request)
      return {
        data: {
          threads: body.thread_ids.map((id) => ({ id, title: title(id), series_cover_image_url: null })),
        },
      }
    },
    'GET /api/v2/reading-mode': () => ({
      data: { bandwidth: null, intent: null, source: null, suggested: false },
    }),
    'GET /api/v2/tags': () => ({ data: { tags: [] } }),
    ...ratingViewHandlers(100, 1),
    ...ratingViewHandlers(200, 2),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  expect(unhandled).toEqual([])
})

describe('RollPage through a committed Roll Again with failing reads (#6029)', () => {
  it('reconciles a lost reroll response without reopening the passed series', async () => {
    renderRollPage()
    await waitFor(() => expect(faces()).toEqual(series(1, 2, 3, 4, 5, 6)))

    fireEvent.click(screen.getByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ }))
    await waitFor(() => expect(screen.getByTestId('reroll-offer')).toBeInTheDocument(), { timeout: SETTLE_SEQUENCE_TIMEOUT_MS })
    expect(serverState.pending).toBe(1)

    // The server committed d8/series 2, but the client received no offer
    // response. Reconciliation must restore the cookie and committed view.
    serverState.die = 8
    serverState.pending = 2
    serverState.rolls += 1
    serverState.lastRollThread = 2
    offerMode = 'timeout'

    fireEvent.click(screen.getByTestId('reroll-offer'))
    await waitFor(() => expect(screen.getByTestId('comic-header-title')).toHaveTextContent('Series 2'))
    expect(readRollSnoozes()).toEqual([1])
    expect(screen.getByTestId('comic-roll-result')).toHaveTextContent('d8')

    fireEvent.click(screen.getByTestId('cancel-roll'))
    await waitFor(() => expect(faces()).toEqual(series(2, 3, 4, 5, 6, 7, 8, 9)))
    expect(screen.getByText('8 comics in the pool')).toBeInTheDocument()
    expect(faces()).not.toContain('Series 1')
  })

  it('keeps the committed winner, shows exact B-I, withholds a pool it cannot vouch for and recovers', async () => {
    renderRollPage()
    await waitFor(() => expect(faces()).toEqual(series(1, 2, 3, 4, 5, 6)))

    // Roll: series 1 is the pending winner.
    fireEvent.click(screen.getByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ }))
    await waitFor(() => expect(screen.getByTestId('reroll-offer')).toBeInTheDocument(), { timeout: SETTLE_SEQUENCE_TIMEOUT_MS })
    expect(serverState.pending).toBe(1)

    // Roll Again commits d8 with series 2 as the winner, but the pool refetch
    // fails. The page stays on Roll and keeps series 2: the stale read still
    // names series 1 pending and must not reopen it.
    fireEvent.click(screen.getByTestId('reroll-offer'))
    // One die renderer, on the full stage, not a second overlay die.
    expect(document.querySelectorAll('[data-testid="main-die-3d"]')).toHaveLength(1)
    expect(screen.queryByTestId('roll-reroll-die')).not.toBeInTheDocument()
    expect(screen.getByTestId('roll-stage')).toContainElement(screen.getByTestId('main-die-3d'))
    // Roll again plays on the first roll's stage (#7494): the old result stays
    // mounted but hidden and inert, and the full-size stage holds the die.
    const rateStage = screen.getByTestId('roll-rate-stage')
    expect(rateStage).toHaveAttribute('hidden')
    expect(rateStage).toHaveAttribute('inert')
    expect(screen.getByTestId('roll-stage')).toBeVisible()
    expect(screen.getByTestId('comic-header-title')).toHaveTextContent('Series 1')
    expect(screen.getByTestId('reroll-offer')).toBeDisabled()
    expect(screen.getByTestId('main-die-3d')).toHaveAttribute('aria-busy', 'true')
    await waitFor(() => expect(serverState.pending).toBe(2))
    await waitFor(() => expect(readRollSnoozes()).toEqual([1]))
    await waitFor(
      () => expect(screen.getByTestId('comic-header-title')).toHaveTextContent('Series 2'),
      { timeout: SETTLE_SEQUENCE_TIMEOUT_MS },
    )
    expect(serverState.rolls).toBe(2)
    expect(screen.queryByText('Session Error')).not.toBeInTheDocument()
    await drainSettledWork()
    expect(screen.queryAllByText('Series 1')).toHaveLength(0)
    expect(screen.getByTestId('reroll-offer')).toBeInTheDocument()

    // Dismiss returns to the board: exactly B-I at d8, never B-F or series 1.
    fireEvent.click(screen.getByTestId('cancel-roll'))
    await waitFor(() => expect(faces()).toEqual(series(2, 3, 4, 5, 6, 7, 8, 9)))
    expect(screen.getByText('8 comics in the pool')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: /^current die d8$/i })).toBeInTheDocument()
    expect(screen.queryByText('Session Error')).not.toBeInTheDocument()
    // Cancel is a local browser-selection clear (#6493): it left the rating
    // view with no write and no follow-up refresh report, even though the
    // pool read is failing. The stale server pointer is harmless (#4340).
    expect(rollWrites().filter((path) => path !== '/api/v2/roll/offer')).toHaveLength(0)
    expect(screen.queryByText(/Roll cancelled, but the page did not refresh/)).not.toBeInTheDocument()

    // A die tap does not reopen the cancelled series: the browser selection
    // is cleared, so neither the die tap nor pending hydration resurrects it.
    expect(readRollPendingSelection(1)).toBeNull()

    // Both reads fail after a die command: the pool is withheld, not stale.
    serverState.failEligible = true
    fireEvent.click(screen.getByRole('button', { name: /^current die d8$/i }))
    fireEvent.click(await screen.findByRole('menuitemradio', { name: 'd10' }))
    await waitFor(() => expect(screen.getByTestId('roll-pool-unavailable')).toBeInTheDocument())
    expect(faces()).toEqual([])
    expect(screen.queryByText('Session Error')).not.toBeInTheDocument()

    // Refresh-only recovery: no write is repeated.
    const writes = rollWrites().length
    serverState.failEligible = false
    fireEvent.click(within(screen.getByTestId('roll-pool-unavailable')).getByRole('button', { name: 'Retry refresh' }))
    await waitFor(() => expect(faces()).toEqual(series(2, 3, 4, 5, 6, 7, 8, 9, 10, 11)))
    expect(screen.getByText('10 comics in the pool')).toBeInTheDocument()
    expect(rollWrites().length).toBe(writes)
  })

  it('surfaces an unmatched authoritative landing on the idle board', async () => {
    renderRollPage()
    await waitFor(() => expect(faces()).toEqual(series(1, 2, 3, 4, 5, 6)))

    // Thread/issue 999 match no displayed face, while result 3 addresses a real
    // one. The fail-safe must refuse the numeric position and the board must
    // say so: Rate never opens, so a rating-only channel would be silent.
    offerMode = 'unmatched999'

    fireEvent.click(screen.getByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ }))

    await waitFor(() => expect(screen.getByTestId('roll-error-notice')).toHaveTextContent(
      'The roll result could not be matched to a die face. Please roll again.',
    ))
    expect(screen.queryByTestId('reroll-offer')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ })).toBeInTheDocument()
  })
})
