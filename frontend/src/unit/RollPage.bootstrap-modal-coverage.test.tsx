import { affinityInsufficientHistory } from './affinityFixtures'
import { render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import RollPage from '../pages/RollPage'
import { ToastProvider } from '../contexts/ToastProvider'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { writeRollSnoozes } from '../services/api-roll'
import { pickRollMoreAction } from './rollMoreActionsTestUtils'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'

const LADDER = [2, 4, 6, 8, 10, 12, 20]
const POOL = [
  { threadId: 1, issueId: 101, title: 'Saga' },
  { threadId: 2, issueId: 201, title: 'Watchmen' },
]

let transport: ReadingListTransport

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

function diceCommands() {
  return transport.calls('POST /api/v2/roll/dice-command')
}

beforeEach(() => {
  vi.stubGlobal('IntersectionObserver', class {
    observe(): void { /* no-op */ }
    unobserve(): void { /* no-op */ }
    disconnect(): void { /* no-op */ }
    takeRecords(): IntersectionObserverEntry[] { return [] }
  })
  writeRollSnoozes([2])
  const handlers: HandlerMap = {
    'GET /api/v2/roll/die-state': () => ({
      data: { die: 6, ladder: LADDER, default_die: 6, last_roll: null },
    }),
    'GET /api/v2/roll/eligible-issue-ids': (request) => {
      const snoozed = (request.query.snoozed?.[0] ?? '').split(',').filter(Boolean).map(Number)
      const pool = POOL.filter((row) => !snoozed.includes(row.threadId))
      return {
        data: {
          die: 6,
          thread_ids: pool.map((row) => row.threadId),
          issue_ids: pool.map((row) => row.issueId),
          pool_reason: 'ready',
          graph_status: 'ok',
          face_plan: {
            die: 6,
            comic_count: pool.length,
            requires_roll: pool.length >= 2,
            resolving_faces: pool.map((_, index) => index + 1),
            faces: pool.map((row, index) => ({
              number: index + 1,
              kind: 'comic',
              thread_id: row.threadId,
              issue_id: row.issueId,
            })),
          },
        },
      }
    },
    'POST /api/v2/issues/cards': (request) => {
      const body = jsonBody<{ issue_ids: number[] }>(request)
      return {
        data: {
          items: body.issue_ids
            .map((issueId) => POOL.find((row) => row.issueId === issueId))
            .filter((row) => row != null)
            .map((row) => ({
              issue_id: row.issueId,
              thread_id: row.threadId,
              thread_title: row.title,
              issue_number: '1',
              status: 'unread',
              mapping_state: 'unmapped',
              has_confirmed_identity: false,
              cover_image_url: null,
            })),
        },
      }
    },
    'GET /api/v2/threads': () => ({
      data: {
        threads: POOL.map((row) => ({ id: row.threadId, title: row.title, status: 'active' })),
        next_page_token: null,
        total_count: POOL.length,
        active_count: POOL.length,
        filtered_count: POOL.length,
      },
    }),
    'POST /api/v2/threads:batchGet': (request) => {
      const body = jsonBody<{ thread_ids: number[] }>(request)
      return {
        data: {
          threads: body.thread_ids
            .map((id) => POOL.find((row) => row.threadId === id))
            .filter((row) => row != null)
            .map((row) => ({ id: row.threadId, title: row.title, series_cover_image_url: null })),
        },
      }
    },
    'GET /api/v2/threads/1/issues': () => ({
      data: {
        issues: [{ id: 101, thread_id: 1, issue_number: '1', status: 'unread', position: 1, created_at: '2026-01-01T00:00:00Z', read_at: null }],
        total_count: 1,
        page_size: 100,
        next_page_token: null,
      },
    }),
    'GET /api/v2/issues/101': () => ({
      data: { id: 101, thread_id: 1, issue_number: '1', status: 'unread', position: 1, created_at: '2026-01-01T00:00:00Z', read_at: null },
    }),
    'POST /api/v2/roll/dice-command': () => ({ data: { die_after: 8 } }),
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
    // The direct-read panel reads ComicVine intelligence/identity and
    // effective tags for the exact issue; unmapped Saga answers null
    // intelligence with an unconfirmed identity.
    'GET /api/v2/issues/101/affinity': () => ({ data: affinityInsufficientHistory(101) }),
    'GET /api/v2/issues/101/reader-context': () => ({ data: null }),
    'GET /api/v2/issues/101/comicvine': () => ({ data: null }),
    'GET /api/v2/tags/effective/issues/101': () => ({
      data: { target_type: 'issue', target_id: 101, direct_tags: [], effective_tags: [] },
    }),
    'GET /api/v2/comicvine/issues/101/identity': () => ({
      data: {
        issue_id: 101,
        thread_id: 1,
        thread_title: 'Saga',
        has_confirmed_identity: false,
        comicvine_issue_id: null,
        confirmed_mappings: [],
        candidate_mappings: [],
        has_unresolved: false,
      },
    }),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.unstubAllGlobals()
  expect(unhandled).toEqual([])
})

describe('RollPage modal coverage', () => {
  it('loads override choices, renders active and snoozed groups, and opens the manual reader from the candidate surface', async () => {
    const user = userEvent.setup()
    renderRollPage()
    await screen.findByRole('button', { name: /^current die d6$/i })

    await pickRollMoreAction(user, 'Pick manually')

    await waitFor(() =>
      expect(
        transport.ledger.requests().some(
          (r) => r.method === 'GET' && r.path === '/api/v2/threads' && r.query.page_size?.[0] === '200',
        ),
      ).toBe(true),
    )
    const picker = await screen.findByRole('combobox')
    await user.click(picker)
    expect(await screen.findByRole('option', { name: 'Saga' })).toBeInTheDocument()
    expect(screen.getByRole('option', { name: 'Watchmen' })).toBeInTheDocument()

    await user.click(screen.getByRole('option', { name: 'Saga' }))
    await user.click(await screen.findByRole('button', { name: 'Open issue card' }))

    // Both entry points now land on the same candidate action surface. Only an
    // explicit read handoff from that surface opens the #6030 manual reader.
    expect(await screen.findByRole('heading', { name: 'Saga' })).toBeInTheDocument()
    expect(screen.queryByTestId('manual-rating-workspace')).not.toBeInTheDocument()
    await user.click(await screen.findByRole('button', { name: 'Read in the reader' }))
    const workspace = await screen.findByTestId('manual-rating-workspace')
    expect(workspace).toContainElement(screen.getByTestId('direct-read-issue-panel'))
    expect(workspace).toHaveTextContent('Saga')
    await waitFor(() => expect(screen.queryByRole('heading', { name: 'Pick manually' })).not.toBeInTheDocument())
  })

  it('opens the manual picker without a pending-offer mutation and retains die selection', async () => {
    const user = userEvent.setup()
    renderRollPage()
    await screen.findByRole('button', { name: /^current die d6$/i })

    await pickRollMoreAction(user, 'Pick manually')
    expect(await screen.findByRole('button', { name: 'Open issue card' })).toBeDisabled()
    await user.click(await screen.findByRole('button', { name: /close modal/i }))
    await waitFor(() => expect(screen.queryByRole('heading', { name: 'Pick manually' })).not.toBeInTheDocument())

    // Die size is picked from the compact menu (#6937), not a dialog.
    await user.click(await screen.findByRole('button', { name: /^current die d6$/i }))
    expect(screen.queryByRole('heading', { name: 'Select Die' })).not.toBeInTheDocument()
    await user.click(await screen.findByRole('menuitemradio', { name: 'd8' }))
    await waitFor(() => expect(diceCommands()).toHaveLength(1))
    expect(jsonBody<{ die?: number }>(diceCommands()[0]!).die).toBe(8)
    await waitFor(() => expect(screen.queryByRole('menu')).not.toBeInTheDocument())
  })
})
