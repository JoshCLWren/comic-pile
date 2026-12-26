import { affinityInsufficientHistory } from './affinityFixtures'
import { fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import RollPage from '../pages/RollPage'
import { ToastProvider } from '../contexts/ToastProvider'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { readRollSnoozes, writeRollSnoozes } from '../services/api-roll'
import type { IssueCard } from '../services/issueCardsApi'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import { chooseRollMoreAction, pickRollMoreAction } from './rollMoreActionsTestUtils'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'

const LADDER = [2, 4, 6, 8, 10, 12, 20]

/** The default eligible window the scoped reads serve (overridable per test). */
interface ServedEligible {
  threadIds: number[]
  issueIds: number[]
  poolReason: string
}

let transport: ReadingListTransport
let servedDie: number
let dieFails: boolean
let eligibleFails: boolean
let servedEligible: ServedEligible
let servedCards: IssueCard[]
let overridePages: boolean

function facePlan(die: number, threadIds: number[], issueIds: number[]) {
  const faces: Array<{ number: number; kind: 'comic'; thread_id: number; issue_id: number } | { number: number; kind: 'roll_again' }> =
    threadIds.map((threadId, index) => ({ number: index + 1, kind: 'comic' as const, thread_id: threadId, issue_id: issueIds[index]! }))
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

function defaultCard(issueId: number, threadId: number, threadTitle: string): IssueCard {
  return {
    issue_id: issueId,
    thread_id: threadId,
    thread_title: threadTitle,
    issue_number: '1',
    status: 'unread',
    mapping_state: 'unmapped',
    has_confirmed_identity: false,
    cover_image_url: null,
  }
}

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

/** The retired board/gallery is replaced by a compact candidate picker (#6045). */
async function openCandidates() {
  const trigger = await screen.findByTestId('roll-candidates-trigger')
  await waitFor(() => expect(trigger).not.toBeDisabled())
  fireEvent.click(trigger)
}

function eligibleRequests() {
  return transport.ledger.requests().filter((r) => r.method === 'GET' && r.path === '/api/v2/roll/eligible-issue-ids')
}

function overridePageRequests() {
  return transport.ledger.requests().filter(
    (r) => r.method === 'GET' && r.path === '/api/v2/threads' && r.query.page_size?.[0] === '200',
  )
}

beforeEach(() => {
  writeRollSnoozes([])
  servedDie = 6
  dieFails = false
  eligibleFails = false
  servedEligible = { threadIds: [1, 2], issueIds: [101, 201], poolReason: 'ready' }
  servedCards = [
    defaultCard(101, 1, 'Saga'),
    defaultCard(201, 2, 'X-Men'),
  ]
  overridePages = false
  const handlers: HandlerMap = {
    'GET /api/v2/roll/die-state': () => {
      if (dieFails) return { status: 500, data: { detail: 'die-state unavailable' } }
      return { data: { die: servedDie, ladder: LADDER, default_die: 6, last_roll: null } }
    },
    'GET /api/v2/roll/eligible-issue-ids': () => {
      if (eligibleFails) return { status: 500, data: { detail: 'eligible-issue-ids unavailable' } }
      return {
        data: {
          die: servedDie,
          thread_ids: servedEligible.threadIds,
          issue_ids: servedEligible.issueIds,
          pool_reason: servedEligible.poolReason,
          graph_status: 'ok',
          face_plan: facePlan(servedDie, servedEligible.threadIds, servedEligible.issueIds),
        },
      }
    },
    'POST /api/v2/issues/cards': (request) => {
      const body = jsonBody<{ issue_ids: number[] }>(request)
      return {
        data: { items: servedCards.filter((card) => body.issue_ids.includes(card.issue_id)) },
      }
    },
    'GET /api/v2/threads': (request) => {
      if (overridePages && request.query.page_size?.[0] === '200') {
        if (request.query.page_token?.[0]) {
          return { data: { threads: [{ id: 10, title: 'Second Choice', status: 'active' }], next_page_token: null } }
        }
        return { data: { threads: [{ id: 9, title: 'First Choice', status: 'active' }], next_page_token: 'page-2' } }
      }
      return {
        data: {
          threads: [
            { id: 1, title: 'Saga', status: 'active' },
            { id: 2, title: 'X-Men', status: 'active' },
          ],
          next_page_token: null,
          total_count: 2,
          active_count: 2,
          filtered_count: 2,
        },
      }
    },
    'POST /api/v2/threads:batchGet': (request) => {
      const body = jsonBody<{ thread_ids: number[] }>(request)
      const titles = new Map<number, string>([
        [1, 'Saga'],
        [2, 'X-Men'],
        [9, 'First Choice'],
        [10, 'Second Choice'],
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
      servedEligible = { threadIds: [1], issueIds: [101], poolReason: 'ready' }
      return { data: { die: 6, replayed: false } }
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
    'GET /api/v2/reading-mode': () => ({
      data: { bandwidth: null, intent: null, source: null, suggested: false },
    }),
    'GET /api/v2/tags': () => ({ data: { tags: [] } }),
    // Candidate-action surfaces read ComicVine intelligence/identity and
    // effective tags for the exact issue; unmapped issues answer null
    // intelligence with an unconfirmed identity (ComicIdentity precedents).
    ...Object.fromEntries([101, 201].flatMap((issueId) => {
      const threadId = issueId === 101 ? 1 : 2
      const threadTitle = issueId === 101 ? 'Saga' : 'X-Men'
      return [
        [`GET /api/v2/issues/${issueId}/affinity`, () => ({ data: affinityInsufficientHistory(issueId) })],
        [`GET /api/v2/issues/${issueId}/reader-context`, () => ({ data: null })],
        [`GET /api/v2/issues/${issueId}/comicvine`, () => ({ data: null })],
        [`GET /api/v2/tags/effective/issues/${issueId}`, () => ({
          data: { target_type: 'issue', target_id: issueId, direct_tags: [], effective_tags: [] },
        })],
        [`GET /api/v2/comicvine/issues/${issueId}/identity`, () => ({
          data: {
            issue_id: issueId,
            thread_id: threadId,
            thread_title: threadTitle,
            has_confirmed_identity: false,
            comicvine_issue_id: null,
            confirmed_mappings: [],
            candidate_mappings: [],
            has_unresolved: false,
          },
        })],
      ]
    })),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

it('renders the bounded scoped pool without Collections state', async () => {
  renderRollPage()
  await openCandidates()

  expect(screen.getByText('Roll')).toBeInTheDocument()
  expect(screen.getByLabelText(/2 in play, 2 matched results/i)).toBeInTheDocument()
  expect(screen.getByRole('button', { name: /Die face \d+: Saga/i })).toBeInTheDocument()
  expect(screen.getByRole('button', { name: /Die face \d+: X-Men/i })).toBeInTheDocument()
  expect(screen.queryByText(/collection/i)).not.toBeInTheDocument()
})

it('renders the scoped eligible order and passes browser snoozes to the resource (#4719)', async () => {
  writeRollSnoozes([99])
  servedEligible = { threadIds: [2], issueIds: [201], poolReason: 'ready' }

  renderRollPage()
  await openCandidates()

  // The scoped endpoint owns which bootstrap faces are in play and their
  // order; the browser snoozes travel on the eligible read itself.
  await waitFor(() =>
    expect(eligibleRequests().some((r) => r.query.snoozed?.[0] === '99')).toBe(true),
  )
  expect(screen.getByLabelText(/1 in play, 1 matched result/i)).toBeInTheDocument()
  expect(screen.getByRole('button', { name: /Die face \d+: X-Men/i })).toBeInTheDocument()
  expect(screen.queryByRole('button', { name: /Die face \d+: Saga/i })).not.toBeInTheDocument()
})

it('drives the pool cutoff and 3D die from scoped die-state when present (#4719)', async () => {
  servedDie = 2

  renderRollPage()
  await openCandidates()

  // Scoped die 2 bounds the visible pool, and the header trigger names it.
  expect(screen.getByLabelText(/2 in play, 2 matched results/i)).toBeInTheDocument()
  expect(screen.getByRole('button', { name: /Die face \d+: Saga/i })).toBeInTheDocument()
  expect(screen.getByRole('button', { name: /Die face \d+: X-Men/i })).toBeInTheDocument()
  expect(screen.queryByRole('button', { name: /Die face \d+: Runaways/i })).not.toBeInTheDocument()
  expect(screen.getByRole('button', { name: /^current die d2$/i })).toBeInTheDocument()
})

it('requests one scoped card batch and prefers its title and issue number (#4719)', async () => {
  servedEligible = { threadIds: [1], issueIds: [11], poolReason: 'ready' }
  servedCards = [{
    issue_id: 11,
    thread_id: 1,
    thread_title: 'Canonical card title',
    issue_number: '9',
    status: 'unread',
    has_confirmed_identity: true,
    mapping_state: 'confirmed',
  }]

  renderRollPage()
  await openCandidates()

  const cardRequests = transport.calls('POST /api/v2/issues/cards')
  expect(cardRequests.some((r) => JSON.stringify(jsonBody<{ issue_ids: number[] }>(r).issue_ids) === '[11]')).toBe(true)
  expect(
    screen.getByRole('button', { name: /Die face \d+: Canonical card title, issue 9/i }),
  ).toBeInTheDocument()
  expect(
    screen.queryByRole('button', { name: /Die face \d+: Bootstrap title/i }),
  ).not.toBeInTheDocument()
})

it('renders the scoped pool reason for the empty-pool copy (#4719)', async () => {
  servedEligible = { threadIds: [], issueIds: [], poolReason: 'all_completed' }
  servedCards = []

  renderRollPage()

  // An explicitly empty scoped result means zero eligible faces, and the
  // scoped reason owns the empty-pool copy.
  expect(await screen.findByText('Every series is completed')).toBeInTheDocument()
  expect(screen.queryByText(/waiting on earlier issues/i)).not.toBeInTheDocument()
})

it('ignores retired diagnostic reports while retaining the active pool (#4441)', async () => {
  renderRollPage()
  await openCandidates()

  expect(screen.queryByText('287 series waiting for earlier issues')).not.toBeInTheDocument()
  expect(screen.queryByText('23 series out of the roll pool')).not.toBeInTheDocument()
  expect(screen.queryByText('2 series waiting for earlier issues')).not.toBeInTheDocument()
  expect(screen.queryByText('1 series out of the roll pool')).not.toBeInTheDocument()
  expect(screen.getByLabelText(/2 in play, 2 matched results/i)).toBeInTheDocument()
})

it('opens the unified exact-issue action surface from a pool item', async () => {
  const user = userEvent.setup()
  renderRollPage()
  await openCandidates()

  await user.click(screen.getByRole('button', { name: /Die face \d+: Saga/i }))

  expect(await screen.findByTestId('roll-candidate-actions-modal')).toBeInTheDocument()
  expect(screen.getByText('Move to Front')).toBeInTheDocument()
  expect(screen.getByText('Snooze')).toBeInTheDocument()
  expect(screen.queryByText('Move to Back')).not.toBeInTheDocument()
  expect(screen.queryByText('Edit Series')).not.toBeInTheDocument()
  await user.click(screen.getByRole('button', { name: 'More' }))
  expect(screen.getByText('Move to Back')).toBeInTheDocument()
  expect(screen.getByText('Edit Series')).toBeInTheDocument()
})

it('loads every active override page only after the modal opens', async () => {
  const user = userEvent.setup()
  overridePages = true

  renderRollPage()
  await screen.findByRole('button', { name: /^current die d6$/i })
  expect(overridePageRequests()).toEqual([])

  await pickRollMoreAction(user, 'Pick manually')

  await waitFor(() => expect(overridePageRequests()).toHaveLength(2))
  expect(overridePageRequests()[1]!.query.page_token?.[0]).toBe('page-2')
  expect(await screen.findByRole('option', { name: 'First Choice' })).toBeInTheDocument()
  expect(await screen.findByRole('option', { name: 'Second Choice' })).toBeInTheDocument()
})

it('uses the scoped die in the die-size selector (#4719)', async () => {
  const user = userEvent.setup()
  servedDie = 2

  renderRollPage()
  await user.click(await screen.findByRole('button', { name: /^current die d2$/i }))
  const sizeMenu = await screen.findByRole('menu', { name: /^current die d2$/i })
  expect(within(sizeMenu).getByRole('menuitemradio', { name: 'd2' })).toHaveAttribute(
    'aria-checked',
    'true',
  )
  // Size selection is its own menu (#6937), never the Reset Dice dialog.
  expect(screen.queryByRole('dialog', { name: 'Select Die' })).toBeNull()
})

it('keeps the last committed die after a scoped refetch error, never a fabricated d6 (#6029)', async () => {
  const user = userEvent.setup()
  // TanStack retains the last committed die (writes seed it) alongside
  // the failed refetch. The page shows that die, not a fabricated d6.
  queryClient.setQueryData(queryKeys.roll.dieState(), {
    die: 2, ladder: LADDER, default_die: 6, last_roll: null,
  })
  dieFails = true

  renderRollPage()
  await user.click(await screen.findByRole('button', { name: /^current die d2$/i }))
  const sizeMenu = await screen.findByRole('menu', { name: /^current die d2$/i })
  expect(within(sizeMenu).getByRole('menuitemradio', { name: 'd2' })).toHaveAttribute(
    'aria-checked',
    'true',
  )
})

it('names the die-size trigger for the event-derived die without an Auto mode (#4353)', async () => {
  const user = userEvent.setup()
  renderRollPage()

  const dieControl = await screen.findByRole('button', { name: /^current die d6$/i })
  expect(dieControl).not.toHaveTextContent('Auto')
  await user.click(dieControl)
  const sizeMenu = await screen.findByRole('menu', { name: /^current die d6$/i })
  expect(within(sizeMenu).queryByRole('menuitemradio', { name: /^auto$/i })).not.toBeInTheDocument()
  expect(screen.queryByRole('dialog', { name: 'Select Die' })).toBeNull()
})

it('shows a retry action when the scoped Roll load fails', async () => {
  const user = userEvent.setup()
  const invalidate = vi.spyOn(queryClient, 'invalidateQueries').mockResolvedValue()
  dieFails = true
  eligibleFails = true

  renderRollPage()
  expect(await screen.findByText('Session Error')).toBeInTheDocument()

  await user.click(screen.getByRole('button', { name: 'Retry' }))
  expect(invalidate).toHaveBeenCalledWith(
    { queryKey: queryKeys.roll.eligibleIssueIdsAll() },
    { throwOnError: true },
  )
  invalidate.mockRestore()
})

function setupResetState(emptyPool: boolean) {
  servedDie = 20
  globalThis.sessionStorage?.removeItem('comicpile:roll:pending-reset')
  writeRollSnoozes([1])
  servedEligible = emptyPool
    ? { threadIds: [], issueIds: [], poolReason: 'ready' }
    : { threadIds: [1], issueIds: [101], poolReason: 'ready' }
  servedCards = [defaultCard(101, 1, 'Saga')]
}

function expectRealResetEffects(eligibleBefore: number): void {
  const resets = transport.calls('POST /api/v2/roll/reset')
  expect(resets).toHaveLength(1)
  expect(jsonBody<{ idempotency_key?: string }>(resets[0]!).idempotency_key)
    .toMatch(/^roll-[0-9a-f]{32}$/)
  expect(readRollSnoozes()).toEqual([])
  expect(eligibleRequests().length).toBeGreaterThan(eligibleBefore)
  expect(transport.calls('POST /api/v2/roll/offer')).toEqual([])
  expect(transport.ledger.requests().filter((r) => r.method === 'PATCH')).toEqual([])
}

it('recovers the real reset flow from browser-only snoozes at zero choice without reading, rating or rewriting history', async () => {
  setupResetState(true)

  renderRollPage()

  expect(await screen.findByText('Every series is snoozed')).toBeInTheDocument()
  expect(eligibleRequests().some((r) => r.query.snoozed?.[0] === '1')).toBe(true)
  const resetButton = screen.getByTestId('reset-dice-zero-choice')
  expect(resetButton).not.toBeDisabled()
  const eligibleBefore = eligibleRequests().length

  fireEvent.click(resetButton)

  await waitFor(() =>
    expect(screen.getByTestId('roll-candidates-trigger')).toHaveTextContent(/Comics in this roll \(1\)/),
  )
  await openCandidates()
  await waitFor(() => expect(screen.getByRole('button', { name: /Die face \d+: Saga/i })).toBeInTheDocument())
  expect(screen.getByRole('button', { name: /current die d6/i })).toBeInTheDocument()
  expectRealResetEffects(eligibleBefore)
})

it('recovers the idle Roll reset action from the die modal with the real reset mutation', async () => {
  setupResetState(false)

  renderRollPage()
  await waitFor(() =>
    expect(screen.getByTestId('roll-candidates-trigger')).toHaveTextContent(/Comics in this roll \(1\)/),
  )
  await openCandidates()
  expect(screen.getByRole('button', { name: /Die face \d+: Saga/i })).toBeInTheDocument()
  expect(screen.queryByText('Every series is snoozed')).not.toBeInTheDocument()
  const eligibleBefore = eligibleRequests().length

  // Reset Dice (not the size selector, #6937) is the path into this dialog,
  // from the More Roll actions menu (#6939).
  chooseRollMoreAction('Reset Dice')
  const dieModal = screen.getByRole('dialog', { name: 'Select Die' })
  const resetButton = within(dieModal).getByTestId('reset-dice')
  expect(resetButton).not.toBeDisabled()
  fireEvent.click(resetButton)

  await waitFor(() => expect(screen.getByRole('button', { name: /current die d6/i })).toBeInTheDocument())
  expectRealResetEffects(eligibleBefore)
})
