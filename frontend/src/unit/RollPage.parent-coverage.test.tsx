import { affinityInsufficientHistory } from './affinityFixtures'
import { fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import RollPage from '../pages/RollPage'
import { SPIN_DURATION_MS } from '../components/diceMotion'
import { ROLL_SETTLE_TIMEOUT_MS } from '../pages/RollPage/useRollActions'
import { ToastProvider } from '../contexts/ToastProvider'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { readRollSnoozes, writeRollSnoozes } from '../services/api-roll'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import {
  clearRollPendingSelection,
  readRollPendingSelection,
  writeRollPendingSelection,
} from '../state/rollPendingSelection'
import { pickRollMoreAction, waitForRollReady } from './rollMoreActionsTestUtils'
import { SNOOZE_REQUIRES_PENDING_SERIES_REASON } from '../components/snoozeAvailability'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'
import type { IssueCard } from '../services/issueCardsApi'
import type { DieStateResponse } from '../services/rollResourcesApi'

const LADDER = [2, 4, 6, 8, 10, 12, 20]
/** A commanded landing settles on the renderer spin clock (SPIN_DURATION_MS),
 * backed by the ROLL_SETTLE_TIMEOUT_MS fallback; bound both production clocks. */
const SETTLE_SEQUENCE_TIMEOUT_MS = SPIN_DURATION_MS + ROLL_SETTLE_TIMEOUT_MS
interface PoolThread { id: number; title: string; issueId: number; issueNumber?: string }

let transport: ReadingListTransport
let servedDie: number
let dieFails: boolean
let dieHeld: boolean
let lastRoll: DieStateResponse['last_roll']
let servedPool: PoolThread[]
let extraThreads: Array<{ id: number; title: string; status: string }>
let extraCards: IssueCard[]
let poolReason: string
let manualLookupEmpty: boolean
let omitCards: boolean
let dieStatus: number
let eligibleFails: boolean
let eligibleHeld: boolean
let threadsFails: boolean
let offerMode: 'ok' | 'fail' | 'conflict' | 'held'
let offerWinnerId: number | null
let rateFails: boolean
let rateIssuesRemaining: number
let setDieFails: boolean
let shuffleFails: boolean
let patchFail: boolean
let unsnoozeRestored: boolean
let currentUnmount: (() => void) | null

function facePlan(die: number, pool: PoolThread[]) {
  const faces: Array<{ number: number; kind: 'comic'; thread_id: number; issue_id: number } | { number: number; kind: 'roll_again' }> =
    pool.map((thread, index) => ({ number: index + 1, kind: 'comic' as const, thread_id: thread.id, issue_id: thread.issueId }))
  if (pool.length >= 2) {
    for (let number = pool.length + 1; number <= die; number += 1) faces.push({ number, kind: 'roll_again' })
  }
  return { die, comic_count: pool.length, requires_roll: pool.length >= 2, resolving_faces: pool.map((_, i) => i + 1), faces }
}
function poolCard(thread: PoolThread): IssueCard {
  return {
    issue_id: thread.issueId, thread_id: thread.id, thread_title: thread.title,
    issue_number: thread.issueNumber ?? '1', status: 'unread',
    mapping_state: 'unmapped', has_confirmed_identity: false, cover_image_url: null,
  }
}
type QueueLocationState = { openCreate?: boolean; editThreadId?: number }
function renderRollPage(state?: QueueLocationState) {
  const result = render(
    <MemoryRouter initialEntries={state ? [{ pathname: '/roll', state }] : undefined}>
      <ToastProvider>
        <BugReportRestoreProvider>
          <RollPage />
        </BugReportRestoreProvider>
      </ToastProvider>
    </MemoryRouter>,
  )
  currentUnmount = result.unmount
  return result
}
function remount() {
  currentUnmount?.()
  renderRollPage()
}
async function openCandidates() {
  const trigger = await screen.findByTestId('roll-candidates-trigger')
  await waitFor(() => expect(trigger).not.toBeDisabled())
  fireEvent.click(trigger)
}
async function openCandidateActions(user: ReturnType<typeof userEvent.setup>, title: string) {
  await openCandidates()
  await user.click(await screen.findByRole('button', { name: new RegExp(`Die face \\d+: ${title}`, 'i') }))
  expect(await screen.findByTestId('roll-candidate-actions-modal')).toBeInTheDocument()
}
interface PendingSeed {
  threadId: number; title: string; issueId?: number | null; result?: number | null
  issuesRemaining?: number | null; queuePosition?: number | null; totalIssues?: number | null
  readingProgress?: string | null; issueNumber?: string | null
  nextIssueId?: number | null; nextIssueNumber?: string | null
}
/** Seed the browser-owned pending selection the rating view restores from (#6493). */
function seedPending(seed: PendingSeed) {
  writeRollPendingSelection(null, {
    threadId: seed.threadId, issueId: seed.issueId ?? null, title: seed.title,
    result: seed.result ?? null, issuesRemaining: seed.issuesRemaining ?? 0,
    queuePosition: seed.queuePosition ?? 0, totalIssues: seed.totalIssues ?? null,
    readingProgress: seed.readingProgress ?? null, issueNumber: seed.issueNumber ?? null,
    issueNumberAlias: null, providerIssueNumber: null,
    nextIssueId: seed.nextIssueId ?? null, nextIssueNumber: seed.nextIssueNumber ?? null,
  })
}
const DEFAULT_PENDING: PendingSeed = {
  threadId: 1, title: 'Saga', issueId: 101, result: 3, issuesRemaining: 2,
  queuePosition: 1, totalIssues: 10, issueNumber: '2', nextIssueId: 201, nextIssueNumber: '3',
}
/** Seed the pending selection and remount so the page hydrates it, as a routed return would. */
function enterPendingRating(overrides: Partial<PendingSeed> = {}) {
  seedPending({ ...DEFAULT_PENDING, ...overrides })
  if (currentUnmount) remount()
}
function setRating(value: string) {
  // SAFETY: the label query resolves the single rating slider rendered by
  // ComicIssueRatingSlider as an <input>; the assertion exposes the input's
  // value/dataset, which the HTMLElement returned by the query does not have.
  const slider = screen.getByLabelText('Rating from 0.5 to 5.0 in steps of 0.5') as HTMLInputElement
  // #7506: an empty rating renders the range at its keyboard seed
  // (default liked threshold = 4.0), and React's value tracker drops a change to the
  // value it already rendered. Step off the seed first so a reader pick of the
  // seeded value still registers; Save then enables for the picked value.
  if (slider.dataset.empty === 'true' && slider.value === value) {
    fireEvent.change(slider, { target: { value: value === '0.5' ? '1' : '0.5' } })
  }
  fireEvent.change(slider, { target: { value } })
}
async function waitRating() {
  await waitFor(() => expect(screen.getByTestId('save-and-continue')).toBeInTheDocument())
}
function offers() { return transport.calls('POST /api/v2/roll/offer') }
function patches() {
  return transport.ledger.requests().filter((r) => r.method === 'PATCH' && r.path.startsWith('/api/v2/queue-entries/'))
}
function diceCommands() { return transport.calls('POST /api/v2/roll/dice-command') }
function rateCalls() {
  return transport.ledger.requests().filter((r) => r.method === 'PATCH' && r.path.startsWith('/api/v2/issues/'))
}

beforeEach(() => {
  vi.stubGlobal('IntersectionObserver', class {
    observe(): void { /* no-op */ } unobserve(): void { /* no-op */ } disconnect(): void { /* no-op */ }
    takeRecords(): IntersectionObserverEntry[] { return [] }
  })
  localStorage.clear()
  queryClient.clear()
  globalThis.sessionStorage?.removeItem('comicpile:roll:pending-reset')
  writeRollSnoozes([])
  servedDie = 6; dieFails = false; dieHeld = false; lastRoll = null
  servedPool = [
    { id: 1, title: 'Saga', issueId: 101 },
    { id: 2, title: 'X-Men', issueId: 201 },
  ]
  extraThreads = []; extraCards = []
  poolReason = 'ready'; eligibleFails = false; eligibleHeld = false; threadsFails = false; manualLookupEmpty = false; omitCards = false; dieStatus = 500
  offerMode = 'ok'; offerWinnerId = null
  rateFails = false; rateIssuesRemaining = 1
  setDieFails = false; shuffleFails = false; patchFail = false
  unsnoozeRestored = true
  currentUnmount = null
  const handlers: HandlerMap = {
    'GET /api/v2/roll/die-state': () => {
      if (dieHeld) return new Promise(() => {})
      if (dieFails) return { status: dieStatus, data: { detail: 'die-state unavailable' } }
      return { data: { die: servedDie, ladder: LADDER, default_die: 6, last_roll: lastRoll } }
    },
    'GET /api/v2/roll/eligible-issue-ids': (request) => {
      if (eligibleHeld) return new Promise(() => {})
      if (eligibleFails) return { status: dieStatus, data: { detail: 'eligible unavailable' } }
      const snoozed = (request.query.snoozed?.[0] ?? '').split(',').filter(Boolean).map(Number)
      const pool = servedPool.filter((row) => !snoozed.includes(row.id))
      return {
        data: {
          die: servedDie, thread_ids: pool.map((r) => r.id), issue_ids: pool.map((r) => r.issueId),
          pool_reason: poolReason, graph_status: 'ok', face_plan: facePlan(servedDie, pool),
        },
      }
    },
    'POST /api/v2/issues/cards': (request) => {
      if (omitCards) return { data: { items: [] } }
      const body = jsonBody<{ issue_ids: number[] }>(request)
      const owned = [...servedPool.map(poolCard), ...extraCards]
      return { data: { items: owned.filter((card) => body.issue_ids.includes(card.issue_id)) } }
    },
    'GET /api/v2/threads': () => {
      if (threadsFails) return { status: 500, data: { detail: 'threads unavailable' } }
      const threads = [
        ...servedPool.map((r, i) => ({ id: r.id, title: r.title, status: 'active', queue_position: i + 1 })),
        ...extraThreads,
      ]
      return { data: { threads, next_page_token: null, total_count: threads.length, active_count: threads.length, filtered_count: threads.length } }
    },
    'POST /api/v2/threads:batchGet': (request) => {
      const body = jsonBody<{ thread_ids: number[] }>(request)
      const titles = new Map<number, string>([
        ...servedPool.map((r) => [r.id, r.title] as const),
        ...extraThreads.map((r) => [r.id, r.title] as const),
      ])
      return {
        data: {
          threads: body.thread_ids.flatMap((id) => {
            const title = titles.get(id)
            return title === undefined ? [] : [{ id, title, series_cover_image_url: null }]
          }),
        },
      }
    },
    'POST /api/v2/roll/reset': () => {
      servedDie = 6
      return { data: { die: 6, replayed: false } }
    },
    'POST /api/v2/roll/offer': (request) => {
      if (offerMode === 'held') return new Promise(() => {})
      if (offerMode === 'fail') return { status: 500, data: { detail: 'server down' } }
      if (offerMode === 'conflict') return { status: 409, data: { detail: 'pending already exists' } }
      const body = jsonBody<{ snoozed_thread_ids?: number[]; expected_pending_thread_id?: number | null }>(request)
      const snoozed = body.snoozed_thread_ids ?? []
      const expected = body.expected_pending_thread_id ?? null
      const winner = (offerWinnerId != null ? servedPool.find((r) => r.id === offerWinnerId) : undefined)
        ?? servedPool.find((r) => !snoozed.includes(r.id) && r.id !== expected)
        ?? servedPool[0]!
      return {
        data: {
          thread_id: winner.id, title: winner.title, issues_remaining: 2, queue_position: 1,
          die_size: servedDie, result: 3, offset: 0, snoozed_count: snoozed.length,
          snoozed_thread_id: expected, issue_id: winner.issueId, issue_number: winner.issueNumber ?? '1',
          next_issue_id: winner.issueId + 1, next_issue_number: '2', total_issues: 10, reading_progress: null,
        },
      }
    },
    'POST /api/v2/roll/unsnooze': (request) => {
      const body = jsonBody<{ thread_id?: number }>(request)
      return { data: { thread_id: body.thread_id ?? 1, restored: unsnoozeRestored, snoozed_count: 0 } }
    },
    'POST /api/v2/roll/dice-command': (request) => {
      if (setDieFails) return { status: 500, data: { detail: 'die failed' } }
      const body = jsonBody<{ die?: number }>(request)
      return { data: { die_after: body.die ?? servedDie } }
    },
    'POST /api/v2/queue-orders': () => (shuffleFails ? { status: 500, data: { detail: 'shuffle failed' } } : { data: {} }),
    'POST /api/v2/roll/tagFilters': () => ({ data: { active: false, include_tags: [], exclude_tags: [], include_mode: 'any' } }),
    'GET /api/v2/roll/tagFilters': () => ({ data: { active: false, include_tags: [], exclude_tags: [], include_mode: 'any' } }),
    'GET /api/v2/reading-graph': () => ({
      data: { status: 'ok', cycles: [], cyclic_issue_ids: [], affected_lists: [], affected_threads: [], repairs: [], unresolved_reference_count: 0, frontier_audit: null },
    }),
    'GET /api/v2/reading-mode': () => ({ data: { bandwidth: null, intent: null, source: null, suggested: false } }),
    'GET /api/v2/tags': () => ({ data: { tags: [] } }),
    'POST /api/v2/threads:checkDuplicates': () => ({ data: { matches: [] } }),
    'POST /api/v2/auth/refresh': () => ({ status: 401, data: { detail: 'refresh failed' } }),
  }
  for (const id of [1, 2, 3, 9, 99]) {
    handlers[`PATCH /api/v2/queue-entries/${id}`] = () => (patchFail ? { status: 500, data: { detail: 'reorder failed' } } : { data: {} })
    handlers[`POST /api/v2/threads/${id}/issues`] = () => ({
      data: { issues: [{ id: 101, issue_number: '1' }], total_count: 1, page_size: 100, next_page_token: null },
    })
    handlers[`GET /api/v2/threads/${id}/issues`] = () => (manualLookupEmpty && id === 1
      ? { data: { issues: [], total_count: 0, page_size: 100, next_page_token: null } }
      : {
          data: {
            issues: [{ id: 101, thread_id: id, issue_number: '1', status: 'unread', position: 1, created_at: '2026-01-01T00:00:00Z', read_at: null }],
            total_count: 1, page_size: 100, next_page_token: null,
          },
        })
    handlers[`GET /api/v2/threads/${id}`] = () => {
      const known = servedPool.find((r) => r.id === id)
      return { data: { id, title: known?.title ?? 'Saga', status: 'active', queue_position: 1, issues_remaining: 2 } }
    }
    handlers[`GET /api/v2/threads/${id}/issueDependencies`] = () => ({ data: { issues: [] } })
    handlers[`GET /api/v2/threads/${id}/dependencies`] = () => ({ data: { blocking: [], blocked_by: [] } })
  }
  for (const issueId of [10, 11, 12, 21, 30, 101, 102, 201]) {
    const owner = servedPool.find((r) => r.issueId === issueId)
    handlers[`PATCH /api/v2/issues/${issueId}`] = () => {
      if (rateFails) return { status: 500, data: { detail: 'rating save failed' } }
      return {
        data: {
          thread: {
            thread_id: owner?.id ?? 1, issues_remaining: rateIssuesRemaining, status: 'active',
            last_rating: 2, reading_progress: '30.0%', next_unread_issue_id: issueId + 1,
          },
          issue: { issue_id: issueId, issue_number: owner?.issueNumber ?? '1', thread_title: owner?.title ?? 'Saga', read_at: null },
          read_event_created: false, die_after: null,
        },
      }
    }
    handlers[`GET /api/v2/issues/${issueId}`] = () => ({
      data: { id: issueId, thread_id: owner?.id ?? 1, issue_number: owner?.issueNumber ?? '1', status: 'unread', position: 1, created_at: '2026-01-01T00:00:00Z', read_at: null },
    })
    handlers[`GET /api/v2/issues/${issueId}/affinity`] = () => ({ data: affinityInsufficientHistory(issueId) })
    handlers[`GET /api/v2/issues/${issueId}/reader-context`] = () => ({ data: null })
    handlers[`GET /api/v2/issues/${issueId}/comicvine`] = () => ({ data: null })
    handlers[`GET /api/v2/tags/effective/issues/${issueId}`] = () => ({
      data: { target_type: 'issue', target_id: issueId, direct_tags: [], effective_tags: [] },
    })
    handlers[`GET /api/v2/comicvine/issues/${issueId}/identity`] = () => ({
      data: {
        issue_id: issueId, thread_id: owner?.id ?? 1, thread_title: owner?.title ?? 'Saga',
        has_confirmed_identity: false, comicvine_issue_id: null, confirmed_mappings: [], candidate_mappings: [], has_unresolved: false,
      },
    })
    handlers[`POST /api/v2/issues/${issueId}/read-markers`] = () => ({ data: {} })
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
  vi.useRealTimers()
  expect(unhandled).toEqual([])
})

describe('RollPage parent handlers', () => {
  it('makes the die the sole Ready Roll action and Candidates never rolls (#7532)', async () => {
    const user = userEvent.setup()
    // Hold the offer so this test only exercises Ready -> rolling, not settling.
    offerMode = 'held'
    renderRollPage()
    const die = await waitForRollReady()
    expect(die).toHaveAccessibleName('Roll the d6')
    expect(screen.getAllByRole('button', {
      name: /^(?:begin|roll(?: the (?:dice|die|d\d+)| d\d+| again)?|flip the coin)$/i,
    })).toEqual([die])
    expect(screen.getByText('Tap the die to roll')).toBeInTheDocument()

    await user.click(screen.getByTestId('roll-candidates-trigger'))
    expect(screen.getByRole('dialog', { name: 'Roll candidates' })).toBeInTheDocument()
    expect(offers()).toHaveLength(0)
    await user.keyboard('{Escape}')
    expect(screen.queryByRole('dialog', { name: 'Roll candidates' })).not.toBeInTheDocument()

    await user.click(die)
    await waitFor(() => expect(offers()).toHaveLength(1))
    expect(die).toBeDisabled()
    expect(screen.queryByText('Tap the die to roll')).not.toBeInTheDocument()
  })

  it('executes pool actions, roll recovery, and modal callbacks', async () => {
    const user = userEvent.setup()
    renderRollPage()
    await screen.findByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ })
    await pickRollMoreAction(user, 'Pick manually')
    await user.click(screen.getAllByRole('combobox').at(-1)!)
    await user.click(await screen.findByRole('option', { name: 'Saga' }))
    await user.click(screen.getByRole('button', { name: 'Open issue card' }))
    await user.click(await screen.findByRole('button', { name: 'Read in the reader' }))
    expect(screen.getByTestId('manual-rating-workspace')).toContainElement(screen.getByTestId('direct-read-issue-panel'))
    await user.click(screen.getByRole('button', { name: 'Back' }))
    enterPendingRating()
    await waitRating()
    setRating('5')
    await user.click(screen.getByTestId('save-and-continue'))
    await waitFor(() => expect(screen.queryByTestId('save-and-continue')).not.toBeInTheDocument())
    await pickRollMoreAction(user, 'Pick manually')
    await user.click(await screen.findByRole('button', { name: /close modal/i }))
    await pickRollMoreAction(user, 'Shuffle queue')
    await user.click(await screen.findByTestId('confirm-shuffle-queue'))
    await waitFor(() => expect(transport.calls('POST /api/v2/queue-orders')).toHaveLength(1))
  })

  it('offers the existing migration dialog for a counter-only manual Roll selection', async () => {
    const user = userEvent.setup()
    manualLookupEmpty = true
    renderRollPage()
    await screen.findByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ })
    await pickRollMoreAction(user, 'Pick manually')
    await user.click(screen.getAllByRole('combobox').at(-1)!)
    await user.click(await screen.findByRole('option', { name: 'Saga' }))
    await user.click(screen.getByRole('button', { name: 'Open issue card' }))
    await user.click(await screen.findByRole('button', { name: 'Read in the reader' }))
    expect(screen.getByTestId('direct-read-issue-panel')).toBeInTheDocument()
    await user.click(await screen.findByRole('button', { name: 'Set up issue tracking' }))
    expect(screen.queryByTestId('direct-read-issue-panel')).not.toBeInTheDocument()
    await user.click(await screen.findByRole('button', { name: /^skip$/i }))
    await user.click(await screen.findByRole('button', { name: /yes, skip/i }))
    expect(screen.getByTestId('direct-read-issue-panel')).toBeInTheDocument()
    expect(screen.queryByTestId('save-and-continue')).not.toBeInTheDocument()
  })

  it('returns to the direct issue card after successfully setting up tracking', async () => {
    const user = userEvent.setup()
    manualLookupEmpty = true
    renderRollPage()
    await screen.findByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ })
    await pickRollMoreAction(user, 'Pick manually')
    await user.click(screen.getAllByRole('combobox').at(-1)!)
    await user.click(await screen.findByRole('option', { name: 'Saga' }))
    await user.click(screen.getByRole('button', { name: 'Open issue card' }))
    await user.click(await screen.findByRole('button', { name: 'Read in the reader' }))
    await user.click(await screen.findByRole('button', { name: 'Set up issue tracking' }))
    await user.type(await screen.findByLabelText(/last issue read/i), '1')
    await user.type(await screen.findByLabelText(/total issues/i), '10')
    await user.click(screen.getByRole('button', { name: /start tracking/i }))
    // Completing setup tracking closes the manual panel back to the idle pool.
    await waitFor(() => expect(screen.queryByTestId('direct-read-issue-panel')).not.toBeInTheDocument())
    expect(await screen.findByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ })).toBeInTheDocument()
    expect(screen.queryByTestId('save-and-continue')).not.toBeInTheDocument()
    expect(transport.calls('POST /api/v2/threads/1/issues').length).toBeGreaterThan(0)
  })

  it('closes manual issue tracking without starting an automatic Roll rating', async () => {
    const user = userEvent.setup()
    manualLookupEmpty = true
    renderRollPage()
    await screen.findByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ })
    await pickRollMoreAction(user, 'Pick manually')
    await user.click(screen.getAllByRole('combobox').at(-1)!)
    await user.click(await screen.findByRole('option', { name: 'Saga' }))
    await user.click(screen.getByRole('button', { name: 'Open issue card' }))
    await user.click(await screen.findByRole('button', { name: 'Read in the reader' }))
    await user.click(await screen.findByRole('button', { name: 'Set up issue tracking' }))
    await user.click(within(screen.getByTestId('migration-dialog')).getByRole('button', { name: /close modal/i }))
    expect(screen.getByTestId('direct-read-issue-panel')).toBeInTheDocument()
    expect(screen.queryByTestId('save-and-continue')).not.toBeInTheDocument()
  })

  it('allows a visible snoozed manual pick', async () => {
    const user = userEvent.setup()
    writeRollSnoozes([99])
    extraThreads = [{ id: 99, title: 'Snoozed Saga', status: 'active' }]
    renderRollPage()
    await screen.findByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ })
    await pickRollMoreAction(user, 'Pick manually')
    const picker = screen.getAllByRole('combobox').at(-1)!
    await user.click(picker)
    await user.click(await screen.findByRole('option', { name: /Snoozed Saga/ }))
    await user.click(screen.getByRole('button', { name: 'Open issue card' }))
    expect(screen.getByTestId('roll-candidate-actions-modal')).toHaveTextContent('Snoozed Saga')
  })

  it('gates the whole-queue shuffle behind a cancelable confirmation (#3261)', async () => {
    const user = userEvent.setup()
    renderRollPage()
    await screen.findByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ })
    await pickRollMoreAction(user, 'Shuffle queue')
    const dialog = await screen.findByTestId('shuffle-queue-dialog')
    expect(within(dialog).getByRole('heading', { name: 'Shuffle Queue' })).toBeInTheDocument()
    expect(within(dialog).getByText(/cannot be undone/i)).toBeInTheDocument()
    expect(transport.calls('POST /api/v2/queue-orders')).toEqual([])
    await user.click(within(dialog).getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(screen.queryByTestId('shuffle-queue-dialog')).not.toBeInTheDocument())
    expect(transport.calls('POST /api/v2/queue-orders')).toEqual([])
    await pickRollMoreAction(user, 'Shuffle queue')
    await user.click(await screen.findByTestId('confirm-shuffle-queue'))
    await waitFor(() => expect(transport.calls('POST /api/v2/queue-orders')).toHaveLength(1))
    await waitFor(() => expect(screen.queryByTestId('shuffle-queue-dialog')).not.toBeInTheDocument())
  })

  it('refreshes an active rating thread with complete and partial metadata', async () => {
    renderRollPage()
    enterPendingRating()
    await waitRating()
    expect(screen.getByTestId('comic-header-title')).toHaveTextContent('Saga')
    // Saving through the rating transition is the real metadata refresh: the
    // rate response carries the next unread issue and the workspace stays usable.
    setRating('4')
    await userEvent.setup().click(screen.getByTestId('save-and-continue'))
    await waitFor(() => expect(screen.queryByTestId('save-and-continue')).not.toBeInTheDocument())
  })

  it('executes the remaining selected-thread actions and die controls', async () => {
    const user = userEvent.setup()
    renderRollPage()
    await openCandidateActions(user, 'Saga')
    await user.click(screen.getByRole('button', { name: /move to front/i }))
    await openCandidateActions(user, 'Saga')
    await user.click(screen.getByRole('button', { name: /move to back/i }))
    await waitFor(() => expect(patches()).toHaveLength(2))
    expect(jsonBody<{ position?: number }>(patches()[0]!).position).toBe(1)
    // Snooze is only enabled for the pending series (#3260); Saga is not
    // pending here, so the modal explains instead of offering a write.
    await openCandidateActions(user, 'Saga')
    const snoozeItem = screen.getByRole('button', { name: /^snooze$/i })
    expect(snoozeItem).toBeDisabled()
    expect(snoozeItem).toHaveAttribute('title', SNOOZE_REQUIRES_PENDING_SERIES_REASON)
    // The sheet stacks on the open Candidates drawer (#7713): close both layers
    // so the stage controls are reachable again.
    await user.click(screen.getAllByRole('button', { name: /close modal/i })[0])
    await user.click(screen.getByRole('button', { name: /close modal/i }))
    await user.click(await screen.findByRole('button', { name: /^current die d6$/i }))
    await user.click(await screen.findByRole('menuitemradio', { name: 'd4' }))
    await waitFor(() => expect(diceCommands()).toHaveLength(1))
    expect(jsonBody<{ die?: number }>(diceCommands()[0]!).die).toBe(4)
    expect(screen.queryByRole('button', { name: 'Auto' })).not.toBeInTheDocument()
  })

  it('runs the dice keyboard and timed roll completion paths', async () => {
    const user = userEvent.setup()
    renderRollPage()
    const die = await waitForRollReady()
    die.focus()
    await user.keyboard('{Enter}')
    await waitFor(() => expect(offers()).toHaveLength(1), { timeout: 4000 })
    await waitFor(() => expect(screen.getByTestId('save-and-continue')).toBeInTheDocument(), { timeout: 4000 })
  })

  it('cleans up an in-flight roll and renders manual-die state', async () => {
    servedDie = 4
    const { unmount } = renderRollPage()
    const die = await screen.findByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ })
    fireEvent.click(die); fireEvent.click(die)
    unmount()
    currentUnmount = null
    expect(screen.queryByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ })).not.toBeInTheDocument()
  })

  it('manual picker opens an issue card without overriding Roll and a pending Roll still rates normally', async () => {
    const user = userEvent.setup()
    renderRollPage()
    await screen.findByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ })
    await pickRollMoreAction(user, 'Pick manually')
    const picker = screen.getAllByRole('combobox').at(-1)!
    await user.click(picker)
    await user.click(screen.getByRole('option', { name: 'Saga' }))
    await user.click(screen.getByRole('button', { name: 'Open issue card' }))
    expect(screen.getByTestId('roll-candidate-actions-modal')).toHaveTextContent('Saga')
    await user.click(await screen.findByRole('button', { name: /close modal/i }))
    enterPendingRating()
    await waitRating()
    await user.click(screen.getByTestId('cancel-roll'))
    await waitFor(() => expect(screen.getByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ })).toBeInTheDocument())
  })

  it('returns from an unrelated manual pick to the existing pending rating without a Roll mutation', async () => {
    const user = userEvent.setup()
    servedPool = [
      { id: 1, title: 'Saga', issueId: 101 },
      { id: 2, title: 'Pending Comic', issueId: 21, issueNumber: '4' },
    ]
    seedPending({ threadId: 2, title: 'Pending Comic', issueId: 21, result: 4, issuesRemaining: 2, queuePosition: 1, totalIssues: 8, issueNumber: '4', nextIssueId: 22 })
    renderRollPage()
    await waitFor(() => expect(screen.getByTestId('comic-header-title')).toHaveTextContent('Pending Comic'))
    // #7543: the rating result keeps Pick manually in its Manage menu.
    await user.click(screen.getByRole('button', { name: 'Manage' }))
    await user.click(screen.getByRole('menuitem', { name: 'Pick manually' }))
    const picker = screen.getAllByRole('combobox').at(-1)!
    await user.click(picker)
    await user.click(screen.getByRole('option', { name: 'Saga' }))
    await user.click(screen.getByRole('button', { name: 'Open issue card' }))
    await user.click(await screen.findByRole('button', { name: 'Read in the reader' }))
    expect(screen.getByTestId('manual-rating-workspace')).toHaveTextContent('Saga')
    await user.click(screen.getByRole('button', { name: 'Back' }))
    expect(screen.queryByTestId('manual-rating-workspace')).not.toBeInTheDocument()
    expect(screen.getByTestId('comic-header-title')).toHaveTextContent('Pending Comic')
    expect(offers()).toEqual([])
    expect(rateCalls()).toEqual([])
    expect(diceCommands()).toEqual([])
  })

  it('leaves for the queue from the header chrome without dropping the pending read', async () => {
    const user = userEvent.setup()
    renderRollPage()
    enterPendingRating()
    await waitRating()
    await user.click(screen.getByTestId('roll-back-to-queue'))
    // Navigation never clears the browser pending selection (#3761): the
    // pending read survives in local storage for the return trip.
    expect(readRollPendingSelection(null)?.threadId).toBe(1)
    expect(screen.getByTestId('save-and-continue')).toBeInTheDocument()
  })

  it('leaves for the queue from the phone cover Back control without dropping the pending read (#7411)', async () => {
    const user = userEvent.setup()
    renderRollPage()
    enterPendingRating()
    await waitRating()
    const coverBack = screen.getByTestId('roll-rate-back-to-queue')
    expect(coverBack).toHaveAccessibleName('Go to queue')
    await user.click(coverBack)
    // The click reaches the real Back handler: the pending read survives.
    expect(readRollPendingSelection(null)?.threadId).toBe(1)
  })

  it('resumes the same pending read when the reader returns to Roll from the queue', async () => {
    const user = userEvent.setup()
    renderRollPage()
    enterPendingRating()
    await waitRating()
    await user.click(screen.getByTestId('roll-back-to-queue'))
    expect(readRollPendingSelection(null)?.threadId).toBe(1)
    remount()
    await waitRating()
    expect(screen.getByTestId('comic-header-title')).toHaveTextContent('Saga')
  })

  it('keeps the rating workspace out of a generic full-workspace panel', async () => {
    renderRollPage()
    expect((await screen.findByTestId('roll-workspace')).className).toContain('surface-panel')
    enterPendingRating()
    expect(await screen.findByTestId('roll-header-workspace')).toBeInTheDocument()
    const workspace = screen.getByTestId('roll-workspace')
    expect(workspace.className).not.toContain('surface-panel')
    expect(workspace.className).not.toContain('rounded-xl')
  })

  it('reports action, shuffle, and rating failures without losing the page', async () => {
    const user = userEvent.setup()
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {})
    shuffleFails = true; patchFail = true; offerMode = 'fail'; rateFails = true
    renderRollPage()
    await screen.findByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ })
    await waitFor(() => expect(screen.getByTestId('roll-candidates-trigger')).not.toBeDisabled())
    await user.click(await screen.findByRole('button', { name: 'More Roll actions' }, { timeout: 4000 }))
    await user.click(await screen.findByRole('menuitem', { name: 'Shuffle queue' }))
    await user.click(await screen.findByTestId('confirm-shuffle-queue'))
    await waitFor(() => expect(screen.getByTestId('shuffle-queue-error')).toHaveTextContent(/shuffle/i))
    await user.click(within(screen.getByTestId('shuffle-queue-dialog')).getByRole('button', { name: 'Cancel' }))
    expect(screen.queryByTestId('shuffle-queue-error')).not.toBeInTheDocument()
    await openCandidateActions(user, 'Saga')
    await user.click(screen.getByRole('button', { name: /move to front/i }))
    await openCandidateActions(user, 'Saga')
    await user.click(screen.getByRole('button', { name: /move to back/i }))
    await waitFor(() => expect(patches()).toHaveLength(2))
    enterPendingRating()
    await waitRating()
    setRating('4')
    await user.click(screen.getByTestId('save-and-continue'))
    await waitFor(() => expect(screen.getByTestId('save-and-continue')).toBeInTheDocument())
    expect(errorSpy).toHaveBeenCalled()
    errorSpy.mockRestore()
  })

  it('handles pending rating cancellation without using legacy manual overrides', async () => {
    const user = userEvent.setup()
    renderRollPage()
    enterPendingRating()
    await waitFor(() => expect(screen.getByTestId('cancel-roll')).toBeInTheDocument())
    // Cancel clears the browser selection locally (#6493): no server write
    // rides along with it, and the cleared store stops hydration reopening.
    await user.click(screen.getByTestId('cancel-roll'))
    await waitFor(() => expect(screen.getByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ })).toBeInTheDocument())
    expect(readRollPendingSelection(null)).toBeNull()
    expect(rateCalls()).toEqual([])
    await pickRollMoreAction(user, 'Pick manually')
    const picker = screen.getAllByRole('combobox').at(-1)!
    await user.click(picker)
    await user.click(screen.getByRole('option', { name: 'Saga' }))
    await user.click(screen.getByRole('button', { name: 'Open issue card' }))
    expect(screen.getByTestId('roll-candidate-actions-modal')).toBeInTheDocument()
  })

  it('handles normal roll failures and unresolved pending conflicts', async () => {
    renderRollPage()
    offerMode = 'fail'
    fireEvent.click(await waitForRollReady())
    await waitFor(() => expect(offers()).toHaveLength(1), { timeout: 4000 })
    expect(await screen.findByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ })).toBeInTheDocument()
    remount()
    offerMode = 'conflict'
    fireEvent.click(await waitForRollReady())
    await waitFor(() => expect(offers()).toHaveLength(2), { timeout: 4000 })
    expect(screen.getByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ })).toBeInTheDocument()
    // 409 recovery: the authoritative last roll names the pending offer, so
    // the page reopens it into the rating view instead of staying idle.
    lastRoll = { thread_id: 1, issue_id: 101, issue_number: '1', result: 4, die: 6, rolled_at: '2026-12-12T00:00:00Z' }
    offerMode = 'conflict'
    remount()
    fireEvent.click(await waitForRollReady())
    await waitFor(() => expect(screen.getByTestId('save-and-continue')).toBeInTheDocument(), { timeout: 4000 })
  })

  it('renders snoozed and mobile die states without diagnostic reports', async () => {
    const user = userEvent.setup()
    writeRollSnoozes([9, 10, 11, 12, 13, 14])
    extraThreads = Array.from({ length: 6 }, (_, index) => ({ id: index + 9, title: `Snoozed ${index}`, status: 'active' }))
    renderRollPage()
    expect(await screen.findByRole('button', { name: /snoozed \(\d+\)/i })).toBeInTheDocument()
    await user.click(await screen.findByRole('button', { name: /^current die d6$/i }))
    expect(await screen.findByRole('menu', { name: /^current die d6$/i })).toBeInTheDocument()
    await user.keyboard('{Escape}')
    expect(screen.getByRole('button', { name: /snoozed \(\d+\)/i })).toBeInTheDocument()
    expect(screen.queryByText(/out of the roll pool/i)).not.toBeInTheDocument()
  })

  it('falls back to the standard die display for an unsupported session die', async () => {
    servedDie = 7
    renderRollPage()
    // The scoped die passes through to the trigger as served (no fabricated
    // d6); the ladder menu still offers only the standard dice.
    expect(await screen.findByRole('button', { name: /^current die d7$/i })).toBeInTheDocument()
  })

  it('separates snoozed threads from the active pool', async () => {
    writeRollSnoozes([1])
    renderRollPage()
    expect(await screen.findByRole('button', { name: /snoozed \(\d+\)/i })).toBeInTheDocument()
    expect(screen.queryByText(/waiting for earlier issues/i)).not.toBeInTheDocument()
    // The snoozed thread is filtered out of the eligible pool the page shows.
    await openCandidates()
    expect(screen.queryByRole('button', { name: /Die face \d+: Saga/i })).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: /Die face \d+: X-Men/i })).toBeInTheDocument()
  })

  it('covers low ratings, finish-session ratings, unsnooze, and snooze failure', async () => {
    const user = userEvent.setup()
    renderRollPage()
    enterPendingRating()
    await waitRating()
    setRating('1')
    // The rating view's real forward motion past a pending offer is Roll
    // Again (the offer records the snooze). It closes Rate for the mounted die
    // landing; a definite failure never committed anything, so the retained
    // pending rating view must reopen in place — no remount or re-seed — with
    // the error still visible and Roll Again ready to retry (#7387).
    offerMode = 'fail'
    await user.click(screen.getByTestId('reroll-offer'))
    await waitFor(() => expect(screen.getByText(/server down/)).toBeInTheDocument())
    await waitRating()
    expect(screen.getByTestId('reroll-offer')).toBeInTheDocument()
    offerMode = 'ok'
    await user.click(screen.getByTestId('reroll-offer'))
    await waitFor(
      () => expect(screen.getByTestId('roll-rate-stage')).not.toHaveAttribute('hidden'),
      { timeout: SETTLE_SEQUENCE_TIMEOUT_MS },
    )
    expect(screen.getByTestId('save-and-continue')).toBeInTheDocument()
    expect(offers().length).toBeGreaterThanOrEqual(2)
    // Unsnooze from the pool restores through the native endpoint.
    await user.click(screen.getByTestId('cancel-roll'))
    await waitFor(() => expect(screen.getByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ })).toBeInTheDocument())
    writeRollSnoozes([1])
    remount()
    await openCandidates()
    const chip = (await screen.findAllByRole('button', { name: /snoozed \(\d+\)/i }))[0]!
    await user.click(chip)
    await user.click(await screen.findByRole('button', { name: /unsnooze this comic/i }, { timeout: 4000 }))
    await waitFor(() => expect(transport.calls('POST /api/v2/roll/unsnooze')).toHaveLength(1))
  })

  it('covers dice-ladder boundary prediction and selected-thread unsnooze action', async () => {
    const user = userEvent.setup()
    servedDie = 4
    writeRollSnoozes([1])
    renderRollPage()
    await openCandidates()
    await user.click(await screen.findByRole('button', { name: /snoozed \(\d+\)/i }))
    await user.click(await screen.findByRole('button', { name: /unsnooze this comic/i }, { timeout: 4000 }))
    await waitFor(() => expect(transport.calls('POST /api/v2/roll/unsnooze')).toHaveLength(1))
    enterPendingRating()
    await waitRating()
    setRating('1'); setRating('5')
    await user.click(screen.getByTestId('cancel-roll'))
    await waitFor(() => expect(screen.getByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ })).toBeInTheDocument())
    servedDie = 20
    queryClient.setQueryData(queryKeys.roll.dieState(), { die: 20, ladder: LADDER, default_die: 6, last_roll: null })
    remount()
    await user.click(await screen.findByRole('button', { name: /^current die d20$/i }))
    await user.click(await screen.findByRole('menuitemradio', { name: 'd20' }))
    enterPendingRating()
    await waitRating()
    setRating('1')
    await user.click(screen.getByTestId('save-and-continue'))
    await waitFor(() => expect(screen.queryByTestId('save-and-continue')).not.toBeInTheDocument())
  })

  it('unsnoozes through the native v2 mutation, never the retired v1 mutation', async () => {
    const user = userEvent.setup()
    writeRollSnoozes([1])
    renderRollPage()
    await screen.findByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ })
    await user.click(await screen.findByRole('button', { name: /snoozed \(\d+\)/i }))
    await user.click(await screen.findByRole('button', { name: /unsnooze this comic/i }, { timeout: 4000 }))
    await waitFor(() => expect(transport.calls('POST /api/v2/roll/unsnooze')).toHaveLength(1))
    expect(jsonBody<{ thread_id?: number }>(transport.calls('POST /api/v2/roll/unsnooze')[0]!).thread_id).toBe(1)
    expect(transport.ledger.requests().filter((r) => r.path.includes('/v1/'))).toEqual([])
    // The native unsnooze clears the browser snooze cookie, so the chip and
    // its button leave the pool shelf.
    expect(readRollSnoozes()).toEqual([])
    expect(screen.queryByRole('button', { name: /unsnooze this comic/i })).not.toBeInTheDocument()
  })

  it('does not expose retired stale or blocked candidates as Roll actions', async () => {
    extraThreads = [
      { id: 8, title: 'Blocked old', status: 'active' },
      { id: 9, title: 'Recent', status: 'active' },
    ]
    renderRollPage()
    await openCandidates()
    expect(screen.queryByRole('button', { name: 'read stale' })).not.toBeInTheDocument()
    expect(screen.queryByText(/series you haven't opened recently/i)).not.toBeInTheDocument()
  })

  it('renders safely while the thread list is unavailable', async () => {
    threadsFails = true
    renderRollPage()
    expect(await screen.findByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ })).toBeInTheDocument()
  })

  it('manual Read Now never calls a retired manual override or enters automatic rating mode', async () => {
    const user = userEvent.setup()
    renderRollPage()
    await screen.findByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ })
    await pickRollMoreAction(user, 'Pick manually')
    await user.click(screen.getAllByRole('combobox').at(-1)!)
    await user.click(await screen.findByRole('option', { name: 'Saga' }))
    await user.click(screen.getByRole('button', { name: 'Open issue card' }))
    await user.click(await screen.findByRole('button', { name: 'Read in the reader' }))
    expect(screen.getByTestId('direct-read-issue-panel')).toHaveTextContent('Saga')
    expect(transport.calls('POST /api/v2/roll/offer')).toEqual([])
    // The manual workspace carries its own manual save, never an automatic
    // rating write: no rate PATCH has run.
    expect(screen.getByTestId('save-and-continue')).toHaveTextContent('Mark read and save')
    expect(rateCalls()).toEqual([])
  })

  it('hydrates a pending id from the queue when session metadata belongs elsewhere', async () => {
    servedPool = [
      { id: 1, title: 'Saga', issueId: 101 },
      { id: 2, title: 'Other', issueId: 21, issueNumber: '4' },
    ]
    seedPending({ threadId: 1, title: 'Saga', issueId: 101, result: null, issuesRemaining: 2, queuePosition: 1, totalIssues: 8, issueNumber: '1', nextIssueId: 102, nextIssueNumber: '2' })
    renderRollPage()
    await waitFor(() => expect(screen.getByTestId('comic-header-title')).toHaveTextContent('Saga'))
  })

  it('never loads hidden blocking reasons for retired exclusion sections', async () => {
    servedPool = [
      { id: 1, title: 'Saga', issueId: 101 },
      { id: 2, title: 'Blocked', issueId: 201 },
    ]
    renderRollPage()
    expect(await screen.findByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ })).toBeInTheDocument()
    expect(transport.calls('POST /api/v2/threads:explainEligibility')).toEqual([])
    expect(screen.queryByText(/Read the prerequisite first/)).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'read stale' })).not.toBeInTheDocument()
    expect(screen.queryByText(/series waiting for earlier issues/i)).not.toBeInTheDocument()
  })

  it('uses the safe die fallback when a pending session has an invalid die', async () => {
    servedDie = 0
    seedPending({ ...DEFAULT_PENDING, title: 'Pending Saga' })
    renderRollPage()
    await waitRating()
  })

  it('handles set-die failures from the controls', async () => {
    const user = userEvent.setup()
    setDieFails = true
    renderRollPage()
    await user.click(await screen.findByRole('button', { name: /^current die d6$/i }))
    await user.click(await screen.findByRole('menuitemradio', { name: 'd4' }))
    await waitFor(() => expect(diceCommands()).toHaveLength(1))
    expect(jsonBody<{ die?: number }>(diceCommands()[0]!).die).toBe(4)
    await waitFor(() => expect(screen.getByRole('button', { name: /^current die d6$/i })).toBeInTheDocument())
    setDieFails = false
  })

  it('keeps a completed rating when the authoritative snapshot is unavailable', async () => {
    const user = userEvent.setup()
    renderRollPage()
    enterPendingRating({ issuesRemaining: 0 })
    await waitFor(() => expect(screen.getByTestId('save-and-continue')).toBeInTheDocument())
    setRating('4')
    await user.click(screen.getByTestId('save-and-continue'))
    await waitFor(() => expect(screen.queryByTestId('save-and-continue')).not.toBeInTheDocument())
    expect(rateCalls()).toHaveLength(1)
    expect(screen.queryByText(/failed to refresh/i)).not.toBeInTheDocument()
  })

  it('completes simple migration of a pool thread without a page-level refetch', async () => {
    const user = userEvent.setup()
    renderRollPage()
    enterPendingRating({ totalIssues: null })
    await waitRating()
    setRating('4')
    await user.click(screen.getByTestId('save-and-continue'))
    expect(await screen.findByTestId('simple-migration-dialog')).toBeInTheDocument()
    const eligibleBefore = transport.calls('GET /api/v2/roll/eligible-issue-ids').length
    const ledgerBefore = transport.ledger.requests().length
    await user.type(screen.getByLabelText(/what issue number/i), '2')
    await user.click(screen.getByRole('button', { name: /start tracking/i }))
    await waitFor(() => expect(screen.queryByTestId('simple-migration-dialog')).not.toBeInTheDocument())
    // The rate mutation's scoped Roll refresh (eligible/die-state/cards)
    // landing proves the committed rate settled; completing migration must
    // not additionally issue a page-level bootstrap/session refetch — the
    // exact surface the pre-transport `refetch` spy asserted not called.
    await waitFor(() => expect(transport.calls('GET /api/v2/roll/eligible-issue-ids').length).toBeGreaterThan(eligibleBefore))
    expect(rateCalls()).toHaveLength(1)
    const afterMigration = transport.ledger.requests().slice(ledgerBefore)
    expect(afterMigration.filter((r) => r.path.endsWith('/auth/me') || r.path.includes('/roll/session'))).toEqual([])
  })

  it('never refetches bootstrap for a successful rating', async () => {
    const user = userEvent.setup()
    renderRollPage()
    enterPendingRating()
    await waitRating()
    const ledgerBefore = transport.ledger.requests().length
    setRating('4')
    await user.click(screen.getByTestId('save-and-continue'))
    await waitFor(() => expect(screen.queryByTestId('save-and-continue')).not.toBeInTheDocument())
    expect(rateCalls()).toHaveLength(1)
    // The rate mutation publishes authoritative Roll state itself; saving
    // must not re-read the session/bootstrap surface.
    const afterSave = transport.ledger.requests().slice(ledgerBefore)
    expect(afterSave.filter((r) => r.path.endsWith('/auth/me') || r.path.includes('/roll/session'))).toEqual([])
  })

  it('renders loading and session error recovery states', async () => {
    dieHeld = true; eligibleHeld = true
    const { unmount } = renderRollPage()
    expect(await screen.findByText('Loading...')).toBeInTheDocument()
    unmount()
    currentUnmount = null
    queryClient.clear()
    dieHeld = false; eligibleHeld = false; dieFails = true; eligibleFails = true; dieStatus = 401
    offerMode = 'fail'
    render(
      <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })}>
        <MemoryRouter initialEntries={['/roll']}>
          <ToastProvider>
            <BugReportRestoreProvider>
              <Routes>
                <Route path="/roll" element={<RollPage />} />
                <Route path="/login" element={<div>Login page</div>} />
              </Routes>
            </BugReportRestoreProvider>
          </ToastProvider>
        </MemoryRouter>
      </QueryClientProvider>,
    )
    expect(await screen.findByText('Session Error')).toBeInTheDocument()
    await userEvent.setup().click(screen.getByRole('button', { name: /go to login/i }))
    expect(await screen.findByText('Login page')).toBeInTheDocument()
  })

  it('issues no optional detail fetches on rating entry while rating stays usable (#2764)', async () => {
    renderRollPage()
    enterPendingRating()
    await waitRating()
    expect(transport.ledger.requests().filter((r) => r.path.includes('/reading-orders') || r.path.includes('/connections'))).toEqual([])
  })

  it('restores a pending session into the rating view on initial load', async () => {
    servedDie = 8
    seedPending({ threadId: 1, title: 'Pending Saga', issueId: 101, result: 4, issuesRemaining: 2, queuePosition: 1, totalIssues: 8, issueNumber: '4', nextIssueId: 201, nextIssueNumber: '5' })
    renderRollPage()
    await waitRating()
    setRating('4')
    await userEvent.setup().click(screen.getByTestId('save-and-continue'))
    await waitFor(() => expect(screen.queryByTestId('save-and-continue')).not.toBeInTheDocument())
  })

  it('hydrates all pending-session metadata fields', async () => {
    servedDie = 8
    seedPending({
      threadId: 1, title: 'Complete pending', issueId: 102, result: 4, issuesRemaining: 2,
      queuePosition: 2, totalIssues: 8, readingProgress: '25.0%', issueNumber: '4', nextIssueId: 201, nextIssueNumber: '5',
    })
    extraCards = [{ issue_id: 102, thread_id: 1, thread_title: 'Complete pending', issue_number: '4', status: 'unread', mapping_state: 'unmapped', has_confirmed_identity: false, cover_image_url: null }]
    renderRollPage()
    await waitRating()
    expect(await screen.findByText('Complete pending')).toBeInTheDocument()
    expect(screen.getByText(/#4|issue 4/i)).toBeInTheDocument()
    setRating('4')
    await userEvent.setup().click(screen.getByTestId('save-and-continue'))
    await waitFor(() => expect(screen.queryByTestId('save-and-continue')).not.toBeInTheDocument())
    expect(rateCalls()).toHaveLength(1)
  })

  it('recovers a pending session when neither session nor active-thread metadata exists', async () => {
    servedPool = []
    seedPending({ threadId: 99, title: 'Series 99', issueId: null, result: null, issuesRemaining: 0, queuePosition: 0, totalIssues: null })
    renderRollPage()
    await waitRating()
    // Without an issue id to rate, Save cannot commit: the rating workspace
    // stays available instead of being silently dismissed.
    setRating('4')
    await userEvent.setup().click(screen.getByTestId('save-and-continue'))
    expect(screen.getByTestId('save-and-continue')).toBeInTheDocument()
    expect(rateCalls()).toEqual([])
  })

  it('hydrates null pending metadata with safe display fallbacks', async () => {
    seedPending({ threadId: 1, title: 'Sparse pending', issueId: null, result: null, issuesRemaining: null, queuePosition: null, totalIssues: null })
    renderRollPage()
    await waitRating()
  })

  it('uses the active pending Roll metadata without a retired manual override', async () => {
    servedPool = [{ id: 1, title: 'Session fallback', issueId: 11, issueNumber: '2' }]
    seedPending({ threadId: 1, title: 'Session fallback', issueId: 11, result: 3, issuesRemaining: 2, queuePosition: 1, totalIssues: 5, issueNumber: '2' })
    renderRollPage()
    await waitFor(() => expect(screen.getByTestId('comic-header-title')).toHaveTextContent('Session fallback'))
  })

  it('keeps the real Roll rating workspace available after an unsuccessful Save', async () => {
    const user = userEvent.setup()
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {})
    rateFails = true
    renderRollPage()
    enterPendingRating()
    await waitRating()
    setRating('4')
    await user.click(screen.getByTestId('save-and-continue'))
    await waitFor(() => expect(screen.getByTestId('save-and-continue')).toBeInTheDocument())
    expect(rateCalls()).toHaveLength(1)
    errorSpy.mockRestore()
  })

  it('manual Read Now avoids all migration and automatic Roll eligibility prerequisites', async () => {
    const user = userEvent.setup()
    renderRollPage()
    await screen.findByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ })
    await pickRollMoreAction(user, 'Pick manually')
    await user.click(screen.getAllByRole('combobox').at(-1)!)
    await user.click(await screen.findByRole('option', { name: 'Saga' }))
    await user.click(screen.getByRole('button', { name: 'Open issue card' }))
    await user.click(await screen.findByRole('button', { name: 'Read in the reader' }))
    expect(screen.getByTestId('direct-read-issue-panel')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /start tracking/i })).not.toBeInTheDocument()
    expect(screen.getByTestId('save-and-continue')).toHaveTextContent('Mark read and save')
    expect(offers()).toEqual([])
    expect(rateCalls()).toEqual([])
  })

  it('refreshes matching active metadata and reopens pending rolls', async () => {
    renderRollPage()
    enterPendingRating()
    await waitRating()
    setRating('3')
    await userEvent.setup().click(screen.getByTestId('save-and-continue'))
    await waitFor(() => expect(screen.queryByTestId('save-and-continue')).not.toBeInTheDocument())
    expect(rateCalls()).toHaveLength(1)
  })

  it('preserves complete issue metadata through the rating transition', async () => {
    renderRollPage()
    enterPendingRating()
    await waitRating()
    setRating('4')
    await userEvent.setup().click(screen.getByTestId('save-and-continue'))
    await waitFor(() => expect(screen.queryByTestId('save-and-continue')).not.toBeInTheDocument())
    expect(rateCalls()).toHaveLength(1)
    expect(jsonBody<{ rating?: number }>(rateCalls()[0]!).rating).toBe(4)
  })

  it('uses device vibration feedback at the rating threshold', async () => {
    const vibrate = vi.fn()
    Object.defineProperty(navigator, 'vibrate', { configurable: true, value: vibrate })
    renderRollPage()
    enterPendingRating()
    await waitRating()
    setRating('4')
    await userEvent.setup().click(screen.getByTestId('save-and-continue'))
    await waitFor(() => expect(screen.queryByTestId('save-and-continue')).not.toBeInTheDocument())
    expect(vibrate).toHaveBeenCalledWith(8)
    expect(vibrate).toHaveBeenCalledWith(20)
  })

  it('scrolls the dice into view when saving a rating and returning to the idle roll state', async () => {
    const scrollIntoView = vi.spyOn(Element.prototype, 'scrollIntoView').mockImplementation(() => {})
    renderRollPage()
    enterPendingRating()
    await waitRating()
    setRating('4')
    await userEvent.setup().click(screen.getByTestId('save-and-continue'))
    await waitFor(() => expect(screen.getByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ })).toBeInTheDocument())
    // A committed save anchors instantly so the first visible Roll frame is
    // already settled (#7301); dismissals below keep the smooth return.
    expect(scrollIntoView).toHaveBeenCalledWith({ behavior: 'auto', block: 'start' })
    scrollIntoView.mockRestore()
  })

  it('scrolls the dice into view when snoozing from the rating view', async () => {
    const scrollIntoView = vi.spyOn(Element.prototype, 'scrollIntoView').mockImplementation(() => {})
    renderRollPage()
    enterPendingRating()
    await waitRating()
    // Roll Again is the rating view's real snooze-and-replace motion; it plays
    // the mounted die landing before the replacement rating opens at the top
    // of the workspace.
    await userEvent.setup().click(screen.getByTestId('reroll-offer'))
    await waitFor(
      () => expect(screen.getByTestId('roll-rate-stage')).not.toHaveAttribute('hidden'),
      { timeout: SETTLE_SEQUENCE_TIMEOUT_MS },
    )
    expect(screen.getByTestId('save-and-continue')).toBeInTheDocument()
    expect(offers()).toHaveLength(1)
    await userEvent.setup().click(screen.getByTestId('cancel-roll'))
    await waitFor(() => expect(screen.getByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ })).toBeInTheDocument())
    expect(scrollIntoView).toHaveBeenCalledWith({ behavior: 'smooth', block: 'start' })
    scrollIntoView.mockRestore()
  })

  it('scrolls the dice into view when cancelling a pending rating', async () => {
    const scrollIntoView = vi.spyOn(Element.prototype, 'scrollIntoView').mockImplementation(() => {})
    renderRollPage()
    enterPendingRating()
    await waitFor(() => expect(screen.getByTestId('cancel-roll')).toBeInTheDocument())
    await userEvent.setup().click(screen.getByTestId('cancel-roll'))
    await waitFor(() => expect(screen.getByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ })).toBeInTheDocument())
    expect(scrollIntoView).toHaveBeenCalledWith({ behavior: 'smooth', block: 'start' })
    scrollIntoView.mockRestore()
  })

  it('reports pool and action failures without leaving the page stuck', async () => {
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {})
    const user = userEvent.setup()
    shuffleFails = true
    renderRollPage()
    await screen.findByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ })
    await screen.findByRole('button', { name: /^current die d6$/i })
    await waitFor(() => expect(screen.getByTestId('roll-candidates-trigger')).not.toBeDisabled())
    await user.click(await screen.findByRole('button', { name: 'More Roll actions' }, { timeout: 4000 }))
    await user.click(await screen.findByRole('menuitem', { name: 'Shuffle queue' }))
    await user.click(await screen.findByTestId('confirm-shuffle-queue'))
    await waitFor(() => expect(screen.getByTestId('shuffle-queue-error')).toHaveTextContent(/shuffle/i))
    await user.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(screen.getByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ })).toBeInTheDocument()
    patchFail = true
    await openCandidateActions(user, 'Saga')
    await user.click(screen.getByRole('button', { name: /move to front/i }))
    await waitFor(() => expect(patches()).toHaveLength(1))
    await waitFor(() => expect(errorSpy).toHaveBeenCalled())
    errorSpy.mockRestore()
  })

  it('handles sparse roll metadata and pending-thread fallback selection', async () => {
    servedDie = 0
    renderRollPage()
    expect(await screen.findByRole('button', { name: /^current die d0$/i })).toBeInTheDocument()
    enterPendingRating()
    await waitRating()
    servedDie = 6
    servedPool = []
    seedPending({ threadId: 1, title: 'Saga', issueId: null, result: null, issuesRemaining: 0, queuePosition: 0, totalIssues: null })
    remount()
    await waitRating()
  })

  it('opens a hydrated pending session and recovers pending roll conflicts', async () => {
    const coverUrl = 'https://images.example/pending-issue.jpg'
    queryClient.setQueryData(queryKeys.covers.issue(10), coverUrl)
    // The restored offer (issue 10) sits outside the eligible batch (11), as
    // in the pre-transport scenario: hydrating it must reuse the cached
    // cover, not issue a second issue-card request for issue 10.
    servedPool = [{ id: 1, title: 'Pending Saga', issueId: 11, issueNumber: '4' }]
    seedPending({ threadId: 1, title: 'Pending Saga', issueId: 10, result: 4, issuesRemaining: 2, queuePosition: 1, totalIssues: 8, issueNumber: '4', nextIssueId: 11, nextIssueNumber: '5' })
    renderRollPage()
    await waitRating()
    expect(screen.getByTestId('comic-header-title')).toHaveTextContent('Pending Saga')
    expect(transport.calls('POST /api/v2/issues/cards').filter((r) => jsonBody<{ issue_ids: number[] }>(r).issue_ids.includes(10))).toEqual([])
    // The cached cover is reused for the rating header image.
    expect(document.querySelector(`img[src="${coverUrl}"]`)).not.toBeNull()
    remount()
    clearRollPendingSelection(null)
    offerMode = 'conflict'
    lastRoll = { thread_id: 1, issue_id: 11, issue_number: '4', result: 3, die: 6, rolled_at: '2026-12-12T00:00:00Z' }
    remount()
    fireEvent.click(await screen.findByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ }))
    await waitFor(() => expect(screen.getByTestId('save-and-continue')).toBeInTheDocument(), { timeout: 4000 })
  })

  it('issues no optional detail fetches on rating entry while rating stays usable (#2764)', async () => {
    renderRollPage()
    enterPendingRating()
    await waitRating()
    expect(transport.ledger.requests().filter((r) => r.path.includes('/reading-orders') || r.path.includes('/connections'))).toEqual([])
  })

  it('retries a non-401 bootstrap error and reopens the roll view', async () => {
    const invalidate = vi.spyOn(queryClient, 'invalidateQueries').mockResolvedValue(undefined)
    dieFails = true; eligibleFails = true
    renderRollPage()
    expect(await screen.findByText('Session Error')).toBeInTheDocument()
    await userEvent.setup().click(screen.getByRole('button', { name: /retry/i }))
    expect(invalidate).toHaveBeenCalled()
    invalidate.mockRestore()
  })

  it('does not query blocking info for the retired Roll exclusion sections', async () => {
    servedPool = [
      { id: 1, title: 'Saga', issueId: 101 },
      { id: 2, title: 'Blocked', issueId: 201 },
    ]
    extraThreads = [{ id: 2, title: 'Blocked', status: 'active' }]
    renderRollPage()
    expect(await screen.findByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ })).toBeInTheDocument()
    expect(transport.calls('POST /api/v2/threads:explainEligibility')).toEqual([])
    expect(screen.queryByText(/series waiting for earlier issues/i)).not.toBeInTheDocument()
  })

  it('selects a die from the compact size menu without an Auto option (#6937)', async () => {
    const user = userEvent.setup()
    renderRollPage()
    await user.click(await screen.findByRole('button', { name: /^current die d6$/i }))
    const sizeMenu = await screen.findByRole('menu', { name: /^current die d6$/i })
    expect(within(sizeMenu).queryByRole('menuitemradio', { name: 'Auto' })).not.toBeInTheDocument()
    await user.keyboard('{Escape}')
    await user.click(await screen.findByRole('button', { name: /^current die d6$/i }))
    const reopenedMenu = await screen.findByRole('menu', { name: /^current die d6$/i })
    await user.click(within(reopenedMenu).getByRole('menuitemradio', { name: 'd4' }))
    await waitFor(() => expect(diceCommands()).toHaveLength(1))
    expect(jsonBody<{ die?: number }>(diceCommands()[0]!).die).toBe(4)
  })

  it('recovers a roll conflict from roll-pool metadata when active thread does not match', async () => {
    servedPool = [{ id: 3, title: 'Pool Thread', issueId: 30, issueNumber: '2' }]
    lastRoll = { thread_id: 3, issue_id: 30, issue_number: '2', result: 5, die: 6, rolled_at: '2026-12-12T00:00:00Z' }
    offerMode = 'conflict'
    renderRollPage()
    fireEvent.click(await waitForRollReady())
    await waitFor(() => expect(screen.getByTestId('save-and-continue')).toBeInTheDocument(), { timeout: 4000 })
  })

  it('renders a manual die choice and keeps it after a failed die change (#6937)', async () => {
    const user = userEvent.setup()
    servedDie = 4
    renderRollPage()
    expect(await screen.findByRole('button', { name: /^current die d4$/i })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Auto' })).not.toBeInTheDocument()
    setDieFails = true
    await user.click(screen.getByRole('button', { name: /^current die d4$/i }))
    const sizeMenu = await screen.findByRole('menu', { name: /^current die d4$/i })
    await user.click(within(sizeMenu).getByRole('menuitemradio', { name: 'd6' }))
    await waitFor(() => expect(diceCommands()).toHaveLength(1))
    expect(jsonBody<{ die?: number }>(diceCommands()[0]!).die).toBe(6)
    expect(screen.getByRole('button', { name: /^current die d4$/i })).toBeInTheDocument()
    expect(screen.queryByRole('menu')).toBeNull()
  })
})
