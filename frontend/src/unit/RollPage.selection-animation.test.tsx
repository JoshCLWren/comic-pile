import { affinityInsufficientHistory } from './affinityFixtures'
import { fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import RollPage from '../pages/RollPage'
import { ToastProvider } from '../contexts/ToastProvider'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { writeRollSnoozes } from '../services/api-roll'
import type { IssueCard } from '../services/issueCardsApi'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'

const LADDER = [2, 4, 6, 8, 10, 12, 20]

interface ServedEligible {
  threadIds: number[]
  issueIds: number[]
  poolReason: string
}

let transport: ReadingListTransport
let servedDie: number
let servedEligible: ServedEligible
let servedCards: IssueCard[]

function facePlan(die: number, threadIds: number[], issueIds: number[]) {
  const faces: Array<{ number: number; kind: 'comic'; thread_id: number; issue_id: number } | { number: number; kind: 'roll_again' }> =
    threadIds.map((threadId, index) => ({ number: index + 1, kind: 'comic' as const, thread_id: threadId, issue_id: issueIds[index]! }))
  if (threadIds.length >= 2) {
    for (let number = threadIds.length + 1; number <= die; number += 1) {
      faces.push({ number, kind: 'roll_again' })
    }
  }
  return { die, comic_count: threadIds.length, requires_roll: threadIds.length >= 2, resolving_faces: threadIds.map((_, index) => index + 1), faces }
}

function card(issueId: number, threadId: number, threadTitle: string): IssueCard {
  return { issue_id: issueId, thread_id: threadId, thread_title: threadTitle, issue_number: '1', status: 'unread', mapping_state: 'unmapped', has_confirmed_identity: false, cover_image_url: null }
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

beforeEach(() => {
  writeRollSnoozes([])
  servedDie = 6
  servedEligible = { threadIds: [1, 2, 3, 4, 5, 6, 7], issueIds: [101, 102, 103, 104, 105, 106, 107], poolReason: 'ready' }
  servedCards = servedEligible.issueIds.map((issueId, index) => card(issueId, servedEligible.threadIds[index]!, `Series ${issueId}`))

  const handlers: HandlerMap = {
    'GET /api/v2/roll/die-state': () => ({ data: { die: servedDie, ladder: LADDER, default_die: 6, last_roll: null } }),
    'GET /api/v2/roll/eligible-issue-ids': () => {
      const cappedThreadIds = servedEligible.threadIds.slice(0, servedDie)
      const cappedIssueIds = servedEligible.issueIds.slice(0, servedDie)
      return {
        data: {
          die: servedDie,
          thread_ids: cappedThreadIds,
          issue_ids: cappedIssueIds,
          eligible_pool_size: servedEligible.threadIds.length,
          pool_reason: servedEligible.poolReason,
          graph_status: 'ok',
          face_plan: facePlan(servedDie, cappedThreadIds, cappedIssueIds),
        },
      }
    },
    'POST /api/v2/issues/cards': (request) => {
      const body = jsonBody<{ issue_ids: number[] }>(request)
      return { data: { items: servedCards.filter((c) => body.issue_ids.includes(c.issue_id)) } }
    },
    'GET /api/v2/threads': () => ({ data: { threads: servedEligible.threadIds.map((id, i) => ({ id, title: `Series ${servedEligible.issueIds[i]}`, status: 'active' })), next_page_token: null, total_count: servedEligible.threadIds.length, active_count: servedEligible.threadIds.length, filtered_count: servedEligible.threadIds.length } }),
    'POST /api/v2/threads:batchGet': (request) => {
      const body = jsonBody<{ thread_ids: number[] }>(request)
      return { data: { threads: body.thread_ids.map((id) => ({ id, title: `Series ${servedEligible.issueIds[servedEligible.threadIds.indexOf(id)] ?? id}`, series_cover_image_url: null })) } }
    },
    'POST /api/v2/roll/reset': () => ({ data: { die: 6, replayed: false } }),
    'GET /api/v2/roll/tagFilters': () => ({ data: { active: false, include_tags: [], exclude_tags: [], include_mode: 'any' } }),
    'GET /api/v2/reading-graph': () => ({ data: { status: 'ok', cycles: [], cyclic_issue_ids: [], affected_lists: [], affected_threads: [], repairs: [], unresolved_reference_count: 0, frontier_audit: null } }),
    'GET /api/v2/reading-mode': () => ({ data: { bandwidth: null, intent: null, source: null, suggested: false } }),
    'GET /api/v2/tags': () => ({ data: { tags: [] } }),
    'POST /api/v2/roll/offer': () => ({
      data: {
        thread_id: 1,
        title: 'Series 101',
        issues_remaining: 1,
        queue_position: 1,
        die_size: servedDie,
        result: 1,
        offset: 0,
        snoozed_count: 0,
        issue_id: 101,
        issue_number: '1',
        next_issue_id: null,
        next_issue_number: null,
        total_issues: 1,
        reading_progress: null,
      },
    }),
    ...Object.fromEntries(servedEligible.issueIds.flatMap((issueId, index) => {
      const threadId = servedEligible.threadIds[index]!
      const threadTitle = `Series ${issueId}`
      return [
        [`GET /api/v2/issues/${issueId}/affinity`, () => ({ data: affinityInsufficientHistory(issueId) })],
        [`GET /api/v2/issues/${issueId}/reader-context`, () => ({ data: null })],
        [`GET /api/v2/issues/${issueId}/comicvine`, () => ({ data: null })],
        [`GET /api/v2/tags/effective/issues/${issueId}`, () => ({ data: { target_type: 'issue', target_id: issueId, direct_tags: [], effective_tags: [] } })],
        [`GET /api/v2/comicvine/issues/${issueId}/identity`, () => ({ data: { issue_id: issueId, thread_id: threadId, thread_title: threadTitle, has_confirmed_identity: false, comicvine_issue_id: null, confirmed_mappings: [], candidate_mappings: [], has_unresolved: false } })],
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

it('uses a non-die selection animation when a seven-item pool is capped to d6 faces', async () => {
  renderRollPage()

  const rollButton = await screen.findByTestId('main-die-3d')
  await waitFor(() => expect(rollButton).not.toBeDisabled())
  fireEvent.click(rollButton)

  await waitFor(() => {
    expect(screen.getByTestId('selection-wheel')).toHaveAttribute('data-selection-animation', 'wheel')
  })
  // The d6 faces cover only 6 threads; eligible_pool_size still reports 7.
  expect(screen.queryByTestId('main-die-3d')).not.toBeInTheDocument()
})
