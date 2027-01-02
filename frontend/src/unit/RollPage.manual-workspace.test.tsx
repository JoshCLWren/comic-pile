/**
 * Issue #8285: the manual reading selection and a rolled result present the
 * same reading workspace — one comic identity, one cover, the same decision
 * and reading-context regions in the same two-region tracks — with the
 * manual-only differences (no reroll, the owned-issue picker, "Picked
 * manually") kept genuinely different rather than redundant.
 *
 * These render against the same intercepted transport as the parent-coverage
 * suite so the two entry paths can be compared side by side.
 */
import { affinityInsufficientHistory } from './affinityFixtures'
import { render, screen, waitFor, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { MemoryRouter } from 'react-router-dom'
import RollPage from '../pages/RollPage'
import { ToastProvider } from '../contexts/ToastProvider'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { writeRollSnoozes } from '../services/api-roll'
import { queryClient } from '../query/queryClient'
import {
  readRollPendingSelection,
  writeRollPendingSelection,
} from '../state/rollPendingSelection'
import { pickRollMoreAction } from './rollMoreActionsTestUtils'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'
import type { IssueCard } from '../services/issueCardsApi'
import { fireEvent } from '@testing-library/react'

const LADDER = [2, 4, 6, 8, 10, 12, 20]
interface PoolThread { id: number; title: string; issueId: number; issueNumber?: string }

let transport: ReadingListTransport
let servedPool: PoolThread[]
let rateFails: boolean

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
    mapping_state: 'unmapped', has_confirmed_identity: false,
    cover_image_url: `https://example.com/${thread.issueId}.jpg`,
  }
}

function renderRollPage() {
  return render(
    <MemoryRouter initialEntries={['/roll']}>
      <ToastProvider>
        <BugReportRestoreProvider>
          <RollPage />
        </BugReportRestoreProvider>
      </ToastProvider>
    </MemoryRouter>,
  )
}

/** Hydrate the rolled rating workspace from a seeded browser pending selection. */
function enterPendingRating(overrides: Partial<PendingSeed> = {}) {
  seedPending({ ...DEFAULT_PENDING, ...overrides })
  renderRollPage()
}
interface PendingSeed {
  threadId: number; title: string; issueId?: number | null; result?: number | null
  issuesRemaining?: number | null; queuePosition?: number | null; totalIssues?: number | null
  readingProgress?: string | null; issueNumber?: string | null
  nextIssueId?: number | null; nextIssueNumber?: string | null
}
const DEFAULT_PENDING: PendingSeed = {
  threadId: 1, title: 'Saga', issueId: 101, result: 3, issuesRemaining: 2,
  queuePosition: 1, totalIssues: 10, issueNumber: '2', nextIssueId: 201, nextIssueNumber: '3',
}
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

function rateCalls() { return transport.ledger.requests().filter((r) => r.method === 'PATCH' && r.path.startsWith('/api/v2/issues/')) }
function offers() { return transport.calls('POST /api/v2/roll/offer') }

function chooseSliderValue(value: string) {
  // SAFETY: the label query resolves the single rating slider rendered by
  // ComicIssueRatingSlider as an <input>; the assertion exposes the input's
  // value/dataset, which the HTMLElement returned by the query does not have.
  const slider = screen.getByLabelText('Rating from 0.5 to 5.0 in steps of 0.5') as HTMLInputElement
  if (slider.dataset.empty === 'true' && slider.value === value) {
    fireEvent.change(slider, { target: { value: value === '0.5' ? '1' : '0.5' } })
  }
  fireEvent.change(slider, { target: { value } })
}

beforeEach(() => {
  vi.stubGlobal('IntersectionObserver', class {
    observe(): void { /* no-op */ } unobserve(): void { /* no-op */ } disconnect(): void { /* no-op */ }
    takeRecords(): IntersectionObserverEntry[] { return [] }
  })
  localStorage.clear()
  queryClient.clear()
  writeRollSnoozes([])
  servedPool = [
    { id: 1, title: 'Saga', issueId: 101 },
    { id: 2, title: 'X-Men', issueId: 201 },
  ]
  rateFails = false
  const handlers: HandlerMap = {
    'GET /api/v2/roll/die-state': () => ({ data: { die: 6, ladder: LADDER, default_die: 6, last_roll: null } }),
    'GET /api/v2/roll/eligible-issue-ids': () => {
      const pool = servedPool
      return {
        data: {
          die: 6, thread_ids: pool.map((r) => r.id), issue_ids: pool.map((r) => r.issueId),
          pool_reason: 'ready', graph_status: 'ok', face_plan: facePlan(6, pool),
        },
      }
    },
    'POST /api/v2/issues/cards': (request) => {
      const body = jsonBody<{ issue_ids: number[] }>(request)
      const owned = servedPool.map(poolCard)
      return { data: { items: owned.filter((card) => body.issue_ids.includes(card.issue_id)) } }
    },
    'GET /api/v2/threads': () => ({
      data: {
        threads: servedPool.map((r, i) => ({ id: r.id, title: r.title, status: 'active', queue_position: i + 1 })),
        next_page_token: null, total_count: servedPool.length, active_count: servedPool.length, filtered_count: servedPool.length,
      },
    }),
    'POST /api/v2/threads:batchGet': (request) => {
      const body = jsonBody<{ thread_ids: number[] }>(request)
      const titles = new Map<number, string>(servedPool.map((r) => [r.id, r.title] as const))
      return {
        data: {
          threads: body.thread_ids.flatMap((id) => {
            const title = titles.get(id)
            return title === undefined ? [] : [{ id, title, series_cover_image_url: null }]
          }),
        },
      }
    },
    'POST /api/v2/roll/reset': () => ({ data: { die: 6, replayed: false } }),
    'POST /api/v2/roll/offer': () => ({
      data: {
        thread_id: 1, title: 'Saga', issues_remaining: 2, queue_position: 1,
        die_size: 6, result: 3, offset: 0, snoozed_count: 0,
        snoozed_thread_id: null, issue_id: 101, issue_number: '1',
        next_issue_id: 102, next_issue_number: '2', total_issues: 10, reading_progress: null,
      },
    }),
    'POST /api/v2/roll/unsnooze': () => ({ data: { thread_id: 1, restored: false, snoozed_count: 0 } }),
    'POST /api/v2/roll/dice-command': (request) => ({ data: { die_after: jsonBody<{ die?: number }>(request).die ?? 6 } }),
    'POST /api/v2/queue-orders': () => ({ data: {} }),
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
  for (const id of [1, 2, 101, 201]) {
    // Threads 1/2 own issues 101/201; the issue-id loop below registers the
    // issue routes, so the next-unread lookup must agree.
    const threadIssueId = id === 1 ? 101 : id === 2 ? 201 : id
    handlers[`PATCH /api/v2/queue-entries/${id}`] = () => ({ data: {} })
    handlers[`POST /api/v2/threads/${id}/issues`] = () => ({
      data: { issues: [{ id: threadIssueId, issue_number: '1' }], total_count: 1, page_size: 100, next_page_token: null },
    })
    handlers[`GET /api/v2/threads/${id}/issues`] = () => ({
      data: {
        issues: [{ id: threadIssueId, thread_id: id, issue_number: '1', status: 'unread', position: 1, created_at: '2026-01-01T00:00:00Z', read_at: null }],
        total_count: 1, page_size: 100, next_page_token: null,
      },
    })
    handlers[`GET /api/v2/threads/${id}`] = () => ({ data: { id, title: id === 2 ? 'X-Men' : 'Saga', status: 'active', queue_position: 1, issues_remaining: 2 } })
    handlers[`GET /api/v2/threads/${id}/issueDependencies`] = () => ({ data: { issues: [] } })
    handlers[`GET /api/v2/threads/${id}/dependencies`] = () => ({ data: { blocking: [], blocked_by: [] } })
  }
  for (const issueId of [101, 102, 201]) {
    const owner = servedPool.find((r) => r.issueId === issueId)
    handlers[`PATCH /api/v2/issues/${issueId}`] = () => {
      if (rateFails) return { status: 500, data: { detail: 'rating save failed' } }
      return {
        data: {
          thread: {
            thread_id: owner?.id ?? 1, issues_remaining: 1, status: 'active',
            last_rating: 2, reading_progress: '30.0%', next_unread_issue_id: issueId + 1,
          },
          issue: { issue_id: issueId, issue_number: '1', thread_title: owner?.title ?? 'Saga', read_at: null },
          read_event_created: false, die_after: null,
        },
      }
    }
    handlers[`GET /api/v2/issues/${issueId}`] = () => ({
      data: { id: issueId, thread_id: owner?.id ?? 1, issue_number: '1', status: 'unread', position: 1, created_at: '2026-01-01T00:00:00Z', read_at: null },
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

/** Open the manual-selection reading workspace through the real Read action. */
async function openManualWorkspace(user: ReturnType<typeof userEvent.setup>, title = 'Saga') {
  renderRollPage()
  await screen.findByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ })
  await pickRollMoreAction(user, 'Pick manually')
  await user.click(screen.getAllByRole('combobox').at(-1)!)
  await user.click(await screen.findByRole('option', { name: title }))
  await user.click(screen.getByRole('button', { name: 'Open issue card' }))
  await user.click(await screen.findByRole('button', { name: 'Read now' }))
  await waitFor(() => expect(screen.getByTestId('manual-rating-workspace')).toBeInTheDocument())
  return screen.getByTestId('manual-rating-workspace')
}


/** Pending rating hydrated from the browser store; reach the manual pick from its Manage menu (#7543). */
async function openManualWorkspaceFromPending(user: ReturnType<typeof userEvent.setup>, title = 'Saga') {
  renderRollPage()
  await waitFor(() => expect(screen.getByTestId('rating-pillars-grid')).toBeInTheDocument())
  await user.click(screen.getByRole('button', { name: 'Manage' }))
  await user.click(await screen.findByRole('menuitem', { name: 'Pick manually' }))
  await user.click(screen.getAllByRole('combobox').at(-1)!)
  await user.click(await screen.findByRole('option', { name: title }))
  await user.click(screen.getByRole('button', { name: 'Open issue card' }))
  await user.click(await screen.findByRole('button', { name: 'Read now' }))
  await waitFor(() => expect(screen.getByTestId('manual-rating-workspace')).toBeInTheDocument())
}

describe('Roll manual reading workspace (#8285)', () => {
  it('presents the same workspace as a rolled result for the exact chosen issue', async () => {
    const user = userEvent.setup()
    const manual = await openManualWorkspace(user)
    // Same two-region tracks, same comic identity, one cover, one title.
    expect(manual).toContainElement(screen.getByTestId('rating-pillars-grid'))
    expect(manual).toContainElement(screen.getByTestId('rating-region-comic'))
    expect(manual).toContainElement(screen.getByTestId('comic-header-title'))
    expect(screen.getByTestId('comic-header-title')).toHaveTextContent('Saga')
    expect(screen.getAllByTestId('comic-header-title')).toHaveLength(1)
    expect(within(screen.getByTestId('rating-region-comic')).getAllByTestId('comic-issue-cover')).toHaveLength(1)
    // Genuine manual differences stay: Pick mid-line, picker link, no reroll.
    expect(screen.getByTestId('comic-roll-result')).toHaveTextContent('Picked manually')
    expect(screen.getByRole('link', { name: 'Choose another owned issue' })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /roll again/i })).not.toBeInTheDocument()
    expect(screen.getByTestId('save-and-continue')).toBeDisabled()
    // The Roll header now carries the same rating chrome as a rolled result.
    expect(screen.getByTestId('roll-header-workspace')).toBeInTheDocument()
    // Both copies of Go to My Comics stay mounted; which one is visible at a
    // given width is proven in Chromium by issue-6671-rate-back-placement.spec.ts.
    expect(within(manual).getByRole('button', { name: 'Go to My Comics' })).toBeInTheDocument()
    expect(screen.getByTestId('roll-back-to-queue')).toBeInTheDocument()
    // The manual read still shows its predicted rating, once (#7023).
    await waitFor(() => expect(within(manual).getByTestId('issue-affinity-panel')).toHaveTextContent('Default estimate'))
  })

  it('opens the exact chosen issue rather than a different next-unread issue', async () => {
    const user = userEvent.setup()
    await openManualWorkspace(user)
    await waitFor(() => expect(screen.getByTestId('comic-header-title')).toHaveTextContent('#1'))
    // The exact-issue request keeps the manual read independent of the roll
    // offer lifecycle.
    expect(offers()).toEqual([])
  })

  it('keeps a pending Roll unrelated to the manual selection across a save', async () => {
    seedPending({ threadId: 2, title: 'X-Men', issueId: 201, result: 4, issuesRemaining: 3, issueNumber: '9', nextIssueId: 202, nextIssueNumber: '10' })
    const user = userEvent.setup()
    await openManualWorkspaceFromPending(user)
    chooseSliderValue('4.5')
    await user.click(screen.getByTestId('save-and-continue'))
    // Saving closes the manual workspace and returns the unrelated pending
    // Roll rating that was waiting underneath, untouched.
    await waitFor(() => expect(screen.getByTestId('comic-header-title')).toHaveTextContent('X-Men'))
    expect(readRollPendingSelection(null)?.threadId).toBe(2)
    expect(rateCalls()).toHaveLength(1)
  })

  it('keeps the workspace and pending selection intact when the save fails', async () => {
    seedPending({ threadId: 2, title: 'X-Men', issueId: 201, result: 4, issuesRemaining: 3, issueNumber: '9', nextIssueId: 202, nextIssueNumber: '10' })
    rateFails = true
    const user = userEvent.setup()
    await openManualWorkspaceFromPending(user)
    chooseSliderValue('4')
    await user.click(screen.getByTestId('save-and-continue'))
    expect(await screen.findByRole('alert')).toBeInTheDocument()
    expect(screen.getByTestId('manual-rating-workspace')).toBeInTheDocument()
    expect(readRollPendingSelection(null)?.threadId).toBe(2)
  })

  it('returns focus to the candidates trigger when the manual selection is cancelled', async () => {
    const user = userEvent.setup()
    await openManualWorkspace(user)
    await user.click(screen.getByRole('button', { name: 'Back' }))
    await waitFor(() => expect(screen.queryByTestId('manual-rating-workspace')).not.toBeInTheDocument())
    expect(document.activeElement).toBe(screen.getByTestId('roll-candidates-trigger'))
  })

  it('renders the rolled workspace with the same shared regions', async () => {
    enterPendingRating()
    await waitFor(() => expect(screen.getByTestId('save-and-continue')).toBeInTheDocument())
    expect(screen.getByTestId('rating-pillars-grid')).toBeInTheDocument()
    expect(screen.getByTestId('rating-region-comic')).toBeInTheDocument()
    expect(screen.getByTestId('comic-header-title')).toBeInTheDocument()
    expect(screen.queryByRole('link', { name: 'Choose another owned issue' })).not.toBeInTheDocument()
  })
})
