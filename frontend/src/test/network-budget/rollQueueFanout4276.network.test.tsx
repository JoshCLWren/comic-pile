import { beforeEach, describe, expect, test } from 'vitest'
import { fireEvent, screen } from '@testing-library/react'
import { setAccessToken } from '../../services/api'
import { writeRollSnoozes } from '../../services/api-roll'
import { writeRollPendingSelection } from '../../state/rollPendingSelection'
import { TEST_USER, renderAppAtRoute } from './appNetworkHarness'
import type { HandlerMap, LedgerHandler } from './requestLedger'

/**
 * #4276 integrated request budget for the Roll and Queue journeys.
 *
 * Each test pins the exact request rows the real AppRoutes tree issues for one
 * user flow, so a regression that adds a bootstrap/session call, a speculative
 * Queue list, a 200-row snooze lookup, or a healthy-graph diagnostic read
 * fails here. See docs/request-fanout-4276.md for the recorded inventory.
 */

beforeEach(() => {
  setAccessToken(null)
  localStorage.clear()
  writeRollSnoozes([])
  // Each flow starts as a fresh page load with no CSRF cookie yet.
  document.cookie = 'csrf_token=; expires=Thu, 01 Jan 1970 00:00:00 GMT; path=/'
})

const card = (issueId: number, threadId: number, title: string, issueNumber: string) => ({
  issue_id: issueId, thread_id: threadId, thread_title: title, issue_number: issueNumber,
  status: 'unread', rating: null, read_at: null, mapping_state: 'unmapped',
  has_confirmed_identity: false, comicvine_issue_id: null, cover_image_url: null,
})

const queueRow = (id: number, title: string) => ({
  id, title, issues_remaining: 3, total_issues: 3, status: 'active', is_blocked: false,
  next_unread_issue_number: '1', queue_position: id, tags: [], series_metadata: null,
  comicvine_mapping: null, notes: null, blocking_reasons: [],
  created_at: '2026-01-01T00:00:00Z', last_activity_at: null,
})

const effectiveTags = (targetType: string, targetId: number): LedgerHandler => () => ({
  data: { target_type: targetType, target_id: targetId, direct_tags: [], effective_tags: [] },
})

function eligible(issueIds: number[], threadIds: number[], graphStatus = 'ok', poolReason = 'ready'): LedgerHandler {
  return () => ({
    data: {
      die: 20, issue_ids: issueIds, thread_ids: threadIds,
      pool_reason: poolReason, graph_status: graphStatus, face_plan: null,
    },
  })
}

function handlers(overrides: HandlerMap = {}): HandlerMap {
  return {
    // Sets the cookie the real server sets, so later writes skip a second CSRF read.
    'GET /api/v2/auth/csrf': () => {
      document.cookie = 'csrf_token=harness-csrf; path=/'
      return { data: { csrf_token: 'harness-csrf' } }
    },
    'GET /api/v2/reading-mode': () => ({ data: null }),
    'GET /api/v2/roll/die-state': () => ({
      data: { die: 20, ladder: [2, 4, 6, 8, 10, 12, 20], default_die: 20, last_roll: null },
    }),
    'GET /api/v2/roll/eligible-issue-ids': eligible([401, 402], [44, 45]),
    'POST /api/v2/issues/cards': () => ({
      data: { items: [card(401, 44, 'Saga', '5'), card(402, 45, 'Paper Girls', '1')] },
    }),
    'GET /api/v2/roll/tagFilters': () => ({
      data: { active: false, include_tags: [], exclude_tags: [], include_mode: 'any' },
    }),
    'GET /api/v2/tags': () => ({ data: { tags: [], next_page_token: null } }),
    'POST /api/v2/threads:batchGet': () => ({
      data: { threads: [{ id: 3532, title: 'The Authority', series_cover_image_url: null }] },
    }),
    'GET /api/v2/threads': ({ query }) => (query.collection
      ? { data: { threads: [], next_page_token: null, total_size: 0 } }
      : { data: { threads: [queueRow(44, 'Saga'), queueRow(45, 'Paper Girls')], next_page_token: null, active_count: 2, total_size: 2 } }),
    'POST /api/v2/reading-boundaries': () => ({ data: { threads: {}, evaluator: 'enabled' } }),
    'POST /api/v2/reading-order-groups:resolveMemberships': () => ({ data: {} }),
    ...overrides,
  }
}

/** Rows that must never appear on these flows, whatever else changes. */
function expectNoForbiddenRows(rows: string[]): void {
  expect(rows.filter((row) => /bootstrap|reading-?sessions/i.test(row))).toEqual([])
  expect(rows.filter((row) => /page_size=200/.test(row))).toEqual([])
}

const ROLL_MOUNT_ROWS = [
  'GET /api/v2/auth/csrf x1',
  'GET /api/v2/auth/me x1',
  'GET /api/v2/reading-mode x1',
  'GET /api/v2/roll/die-state x1',
  'GET /api/v2/roll/tagFilters x1',
  'GET /api/v2/tags?search=physical x1',
  'POST /api/v2/issues/cards x1',
]

describe('#4276 Roll and Queue request budget', () => {
  test('healthy Roll reload with one snoozed series reads only that series', async () => {
    writeRollSnoozes([3532])
    const app = renderAppAtRoute('/', { auth: 'authenticated', handlers: handlers() })
    await app.settle()

    const rows = app.rows()
    expect(rows).toEqual([
      ...ROLL_MOUNT_ROWS.slice(0, 4),
      'GET /api/v2/roll/eligible-issue-ids?snoozed=3532 x1',
      ...ROLL_MOUNT_ROWS.slice(4),
      'POST /api/v2/threads:batchGet x1',
    ].sort())
    // A healthy graph needs no diagnostic read, and the snooze is one exact id.
    expect(rows.some((row) => row.startsWith('GET /api/v2/reading-graph'))).toBe(false)
    expect(rows.some((row) => row.startsWith('GET /api/v2/threads'))).toBe(false)
    expectNoForbiddenRows(rows)
    expect(app.ledger.unhandled()).toEqual([])
  })

  test('empty Roll with no snoozes skips cards, graph, and snooze lookups', async () => {
    const app = renderAppAtRoute('/', {
      auth: 'authenticated',
      handlers: handlers({ 'GET /api/v2/roll/eligible-issue-ids': eligible([], [], 'ok', 'no_series') }),
    })
    await app.settle()

    const rows = app.rows()
    expect(rows).toEqual([
      // With nothing to post, the page never needs a CSRF token either.
      ...ROLL_MOUNT_ROWS.filter((row) => !/^(POST \/api\/v2\/issues\/cards|GET \/api\/v2\/auth\/csrf)/.test(row)),
      'GET /api/v2/roll/eligible-issue-ids x1',
    ].sort())
    expectNoForbiddenRows(rows)
    expect(app.ledger.unhandled()).toEqual([])
  })

  test('unhealthy graph recovers with one diagnostic graph read', async () => {
    const app = renderAppAtRoute('/', {
      auth: 'authenticated',
      handlers: handlers({ 'GET /api/v2/roll/eligible-issue-ids': eligible([401, 402], [44, 45], 'cycle') }),
    })
    await app.settle()

    const rows = app.rows()
    expect(rows).toEqual([
      ...ROLL_MOUNT_ROWS,
      'GET /api/v2/reading-graph x1',
      'GET /api/v2/roll/eligible-issue-ids x1',
    ].sort())
    expectNoForbiddenRows(rows)
    expect(app.ledger.unhandled()).toEqual([])
  })

  test('navigating Roll to Queue loads the Queue once and Roll adds no list call', async () => {
    const app = renderAppAtRoute('/', { auth: 'authenticated', handlers: handlers() })
    await app.settle()
    // Roll itself must not prefetch any Queue list.
    expect(app.rows().some((row) => row.startsWith('GET /api/v2/threads'))).toBe(false)

    const toQueue = app.ledger.mark()
    await app.navigate('/queue')
    const queueRows = app.rows(app.ledger.since(toQueue))
    expect(queueRows).toEqual([
      'GET /api/v2/reading-graph x1',
      'GET /api/v2/threads?collection=completed&page_size=50&sort=created x1',
      'GET /api/v2/threads?collection=excluded&page_size=50&sort=created x1',
      'GET /api/v2/threads?page_size=50&sort=position x1',
      'POST /api/v2/reading-boundaries x1',
      'POST /api/v2/reading-order-groups:resolveMemberships x1',
    ])
    expectNoForbiddenRows(queueRows)

    const backToRoll = app.ledger.mark()
    await app.navigate('/')
    expect(app.rows(app.ledger.since(backToRoll))).toEqual(['GET /api/v2/reading-mode x1'])
    expect(app.ledger.unhandled()).toEqual([])
  })

  test('Read/Rate then next Roll writes once and rolls once', async () => {
    writeRollPendingSelection(TEST_USER.id, {
      threadId: 44, issueId: 401, title: 'Saga', issuesRemaining: 3, queuePosition: 1,
      totalIssues: 5, issueNumber: '5', nextIssueId: 401, nextIssueNumber: '5',
    })
    const app = renderAppAtRoute('/', {
      auth: 'authenticated',
      handlers: handlers({
        'PATCH /api/v2/issues/401': () => ({
          data: {
            die_after: 20,
            issue: { issue_id: 401, issue_number: '5', thread_id: 44, thread_title: 'Saga', read_at: '2026-12-13T00:00:00Z' },
            thread: { thread_id: 44, issues_remaining: 2, status: 'active', last_rating: 4, reading_progress: 'in_progress', next_unread_issue_id: 402 },
            read_event_created: true,
          },
        }),
        'GET /api/v2/tags/effective/issues/401': effectiveTags('issue', 401),
        'GET /api/v2/tags/effective/issues/402': effectiveTags('issue', 402),
        'GET /api/v2/tags/effective/threads/44': effectiveTags('thread', 44),
        'GET /api/v2/tags/effective/threads/45': effectiveTags('thread', 45),
        'GET /api/v2/issues/401/comicvine': () => ({ data: null }),
        'GET /api/v2/issues/402/comicvine': () => ({ data: null }),
        'GET /api/v2/comicvine/issues/401/identity': () => ({ data: null }),
        'POST /api/v2/roll/offer': () => ({
          data: {
            thread_id: 45, id: 45, title: 'Paper Girls', issues_remaining: 3, queue_position: 2,
            total_issues: 3, reading_progress: '0%', issue_id: 402, issue_number: '1',
            next_issue_id: 402, next_issue_number: '1', die_size: 20, result: 2, offset: 0, snoozed_count: 0,
          },
        }),
      }),
    })
    await app.settle()
    expectNoForbiddenRows(app.rows())

    const rate = app.ledger.mark()
    await app.perform('mark read and save', () => {
      fireEvent.click(screen.getByRole('button', { name: /mark read/i }))
    })
    await app.settle()
    const rateRows = app.rows(app.ledger.since(rate))
    expect(rateRows.filter((row) => row.startsWith('PATCH '))).toEqual(['PATCH /api/v2/issues/401 x1'])
    expect(rateRows.filter((row) => row.startsWith('GET /api/v2/roll/eligible-issue-ids'))).toHaveLength(1)
    expect(rateRows.some((row) => row.startsWith('GET /api/v2/auth/csrf'))).toBe(false)
    expect(rateRows.some((row) => row.startsWith('GET /api/v2/reading-graph'))).toBe(false)
    expectNoForbiddenRows(rateRows)

    const roll = app.ledger.mark()
    await app.perform('roll the dice', () => {
      fireEvent.click(screen.getByRole('button', { name: 'Roll the dice' }))
    })
    await app.settle()
    expect(app.rows(app.ledger.since(roll))).toEqual(['POST /api/v2/roll/offer x1'])
    expect(app.ledger.unhandled()).toEqual([])
  })
})
