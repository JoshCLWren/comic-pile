import { affinityInsufficientHistory } from '../../unit/affinityFixtures'
import { beforeEach, describe, expect, test } from 'vitest'
import { fireEvent, screen, within } from '@testing-library/react'
import { COMPLETED_PAGE_SIZE } from '../../hooks/useCompletedThreads'
import { EXCLUDED_PAGE_SIZE, QUEUE_PAGE_SIZE } from '../../hooks/useQueue'
import { setAccessToken } from '../../services/api'
import { writeRollSnoozes } from '../../services/api-roll'
import { writeRollPendingSelection } from '../../state/rollPendingSelection'
import { TEST_USER, renderAppAtRoute } from './appNetworkHarness'
import type { HandlerMap, LedgerHandler, RecordedRequest } from './requestLedger'
import {
  BOUNDARIES, CYCLE_GRAPH, HEALTHY_GRAPH, PAPER_GIRLS_QUEUE_ROW, SAGA_QUEUE_ROW, queueRow,
} from './rollQueueFanout4276.fixtures'

/**
 * #4276 integrated request budget for the Roll and Queue journeys.
 *
 * Each test pins the exact request rows the real AppRoutes tree issues for one
 * user flow, so a regression that adds a bootstrap/session call, a speculative
 * Queue list, a 200-row snooze lookup, or a healthy-graph diagnostic read
 * fails here. The Queue and graph-recovery flows also pin the rendered
 * semantics those requests exist for (cursor ordering, counts, maintenance,
 * covers, repair actions) and the measured response sizes at the transport.
 * See docs/request-fanout-4276.md for the recorded inventory.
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
    'GET /api/v2/users/me/preferences': () => ({
      data: { liked_threshold: 3, selection_animation_preference: 'auto', special_faces_enabled: true },
    }),
    'POST /api/v2/threads:batchGet': () => ({
      data: { threads: [{ id: 3532, title: 'The Authority', series_cover_image_url: null }] },
    }),
    'GET /api/v2/threads': ({ query }) => {
      if (query.collection?.[0] === 'completed') {
        // One cursor page, then a second page with no continuation.
        return query.page_token?.[0]
          ? { data: { threads: [queueRow(47, 'Second Finished Saga', { status: 'completed', issues_remaining: 0 })], next_page_token: null, total_size: 2 } }
          : { data: { threads: [queueRow(46, 'Finished Saga', { status: 'completed', issues_remaining: 0 })], next_page_token: 'completed-cursor-1', total_size: 2 } }
      }
      if (query.collection?.[0] === 'excluded') {
        return {
          data: {
            threads: [queueRow(48, 'Excluded Saga', {
              status: 'excluded', issues_remaining: 4,
              queue_exclusion_group: {
                id: 9, source_kind: 'reading_list', source_id: 7,
                source_name: 'Fixture Reading List',
              },
            })],
            next_page_token: null, total_size: 1,
          },
        }
      }
      return {
        data: {
          threads: [SAGA_QUEUE_ROW(), PAPER_GIRLS_QUEUE_ROW()],
          next_page_token: null, active_count: 2, filtered_count: 2, total_size: 2,
        },
      }
    },
    'POST /api/v2/reading-boundaries': () => ({ data: BOUNDARIES }),
    ...overrides,
  }
}

/** Rows that must never appear on these flows, whatever else changes. */
function expectNoForbiddenRows(rows: string[]): void {
  expect(rows.filter((row) => /bootstrap|reading-?sessions/i.test(row))).toEqual([])
  expect(rows.filter((row) => /page_size=200/.test(row))).toEqual([])
}

/** The request bodies these flows send: id batches and a repair preview. */
type ExpectedBody =
  | { issue_ids: number[] }
  | { thread_ids: number[] }
  | { action: string; list_id: number; issue_id: number | null; prerequisite_id: number | null; confirm: boolean }

function expectBody(requests: RecordedRequest[], url: string, expected: ExpectedBody): void {
  const request = requests.find((candidate) => candidate.url === url)
  expect(request, url).toBeDefined()
  expect(JSON.parse(request?.body ?? 'null')).toEqual(expected)
}

/** Measured JSON response bytes keyed by canonical request row. */
function responseBytesByRow(requests: RecordedRequest[]) {
  return Object.fromEntries(requests.flatMap((request) =>
    request.responseBytes === undefined ? [] : [[request.url, request.responseBytes] as const]))
}

function totalResponseBytes(requests: RecordedRequest[]): number {
  return requests.reduce((total, request) => total + (request.responseBytes ?? 0), 0)
}

const ROLL_MOUNT_ROWS = [
  'GET /api/v2/auth/csrf x1',
  'GET /api/v2/auth/me x1',
  'GET /api/v2/reading-mode x1',
  'GET /api/v2/roll/die-state x1',
  'GET /api/v2/roll/tagFilters x1',
  'GET /api/v2/tags?search=physical x1',
  'GET /api/v2/users/me/preferences x1',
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
    expect(screen.queryByTestId('reading-graph-problem')).not.toBeInTheDocument()
    expect(rows.some((row) => row.startsWith('GET /api/v2/threads'))).toBe(false)
    expectNoForbiddenRows(rows)
    // The batches ask only for the visible pool and the one snoozed series.
    const requests = app.ledger.requests()
    expectBody(requests, 'POST /api/v2/issues/cards', { issue_ids: [401, 402] })
    expectBody(requests, 'POST /api/v2/threads:batchGet', { thread_ids: [3532] })
    expect(responseBytesByRow(requests)).toEqual({
      'GET /api/v2/auth/csrf': 29,
      'GET /api/v2/auth/me': 67,
      'GET /api/v2/reading-mode': 4,
      'GET /api/v2/roll/die-state': 72,
      'GET /api/v2/roll/eligible-issue-ids?snoozed=3532': 112,
      'GET /api/v2/roll/tagFilters': 73,
      'GET /api/v2/tags?search=physical': 34,
      'GET /api/v2/users/me/preferences': 90,
      'POST /api/v2/issues/cards': 472,
      'POST /api/v2/threads:batchGet': 79,
    })
    expect(totalResponseBytes(requests)).toBe(1032)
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
    expect(totalResponseBytes(app.ledger.requests())).toBe(444)
    expect(app.ledger.unhandled()).toEqual([])
  })

  test('unhealthy graph recovers with one diagnostic graph read', async () => {
    const app = renderAppAtRoute('/', {
      auth: 'authenticated',
      handlers: handlers({
        'GET /api/v2/roll/eligible-issue-ids': eligible([401, 402], [44, 45], 'cycle'),
        'GET /api/v2/reading-graph': () => ({ data: CYCLE_GRAPH }),
        'POST /api/v2/reading-graph/repairs': () => ({
          data: {
            applied: false, status_before: 'cycle', status_after: 'ok',
            removed: 'Fixture Reading List deleted', graph: HEALTHY_GRAPH,
          },
        }),
      }),
    })
    await app.settle()

    const rows = app.rows()
    expect(rows).toEqual([
      // The pool batch plus one bounded batch for the cycle's exact issues.
      ...ROLL_MOUNT_ROWS.filter((row) => row !== 'POST /api/v2/issues/cards x1'),
      'POST /api/v2/issues/cards x2',
      'GET /api/v2/reading-graph x1',
      'GET /api/v2/roll/eligible-issue-ids x1',
    ].sort())
    expectNoForbiddenRows(rows)
    expect(responseBytesByRow(app.ledger.requests().filter(
      (request) => request.url === 'GET /api/v2/reading-graph',
    ))).toEqual({ 'GET /api/v2/reading-graph': 879 })

    // The one diagnostic read renders the recovery card for the stored cycle:
    // the named loop, the waiting-on edge, and the server's repair option.
    expect(screen.getByTestId('reading-graph-problem')).toBeInTheDocument()
    expect(screen.getByText('Reading order needs repair')).toBeInTheDocument()
    expect(screen.getByText('Ordering cycle')).toBeInTheDocument()
    expect(screen.getByText(/Saga #5 starts a loop through 1 ordering steps/)).toBeInTheDocument()
    expect(screen.getByText(/waits for/)).toBeInTheDocument()
    expect(screen.getByText(/fixture strict order/)).toBeInTheDocument()

    // Previewing the repair is one bounded write that asks, but does not apply.
    const preview = app.ledger.mark()
    await app.perform('preview the graph repair', () => {
      fireEvent.click(screen.getByRole('button', { name: /Delete Reading List/ }))
    })
    const previewRequests = app.ledger.since(preview)
    expect(app.rows(previewRequests)).toEqual(['POST /api/v2/reading-graph/repairs x1'])
    expectBody(previewRequests, 'POST /api/v2/reading-graph/repairs', {
      action: 'delete_list', list_id: 7, issue_id: null, prerequisite_id: null,
      confirm: false,
    })
    expect(responseBytesByRow(previewRequests)).toEqual({
      'POST /api/v2/reading-graph/repairs': 268,
    })
    expect(screen.getByText('Fixture Reading List deleted')).toBeInTheDocument()
    expect(screen.getByText(/This will restore eligibility/)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Apply repair' })).toBeInTheDocument()
    expect(app.ledger.unhandled()).toEqual([])
  })

  test('navigating Roll to Queue loads the Queue once and Roll adds no list call', async () => {
    const app = renderAppAtRoute('/', { auth: 'authenticated', handlers: handlers() })
    await app.settle()
    // Roll itself must not prefetch any Queue list.
    expect(app.rows().some((row) => row.startsWith('GET /api/v2/threads'))).toBe(false)

    const toQueue = app.ledger.mark()
    await app.navigate('/queue')
    const queueRequests = app.ledger.since(toQueue)
    const queueRows = app.rows(queueRequests)
    // Page sizes come from the hooks that issue the requests (the single
    // frontend owner of each value), not from literals duplicated here.
    expect(queueRows).toEqual([
      'GET /api/v2/reading-graph x1',
      `GET /api/v2/threads?collection=completed&page_size=${COMPLETED_PAGE_SIZE}&sort=created x1`,
      `GET /api/v2/threads?collection=excluded&page_size=${EXCLUDED_PAGE_SIZE}&sort=created x1`,
      `GET /api/v2/threads?page_size=${QUEUE_PAGE_SIZE}&sort=position x1`,
      'POST /api/v2/reading-boundaries x1',
    ])
    expectNoForbiddenRows(queueRows)
    // The boundary batch asks only about the visible rows, far under the server
    // 200-id ceiling. A blocked row fetches its detail cards only when expanded
    // (#7827), so the collapsed Queue mount requests none.
    expectBody(queueRequests, 'POST /api/v2/reading-boundaries', { thread_ids: [44, 45] })
    expect(responseBytesByRow(queueRequests)).toEqual({
      'GET /api/v2/reading-graph': 157,
      [`GET /api/v2/threads?collection=completed&page_size=${COMPLETED_PAGE_SIZE}&sort=created`]: 413,
      [`GET /api/v2/threads?collection=excluded&page_size=${EXCLUDED_PAGE_SIZE}&sort=created`]: 509,
      [`GET /api/v2/threads?page_size=${QUEUE_PAGE_SIZE}&sort=position`]: 1281,
      'POST /api/v2/reading-boundaries': 917,
    })
    expect(totalResponseBytes(queueRequests)).toBe(3277)

    // Active rows keep server cursor order and carry their counts and covers.
    const activeCards = screen.getAllByTestId('queue-thread-item')
    expect(
      activeCards.map((cardElement) =>
        within(cardElement).getByRole('button', { name: /^Open (Saga|Paper Girls)$/ }).getAttribute('aria-label'),
      ),
    ).toEqual(['Open Saga', 'Open Paper Girls'])
    expect(screen.getByText('2 of 2 series')).toBeInTheDocument()
    const [sagaCard, paperCard] = activeCards
    expect(within(sagaCard).getByText('#1')).toBeInTheDocument()
    expect(within(sagaCard).getByText('Next #5')).toBeInTheDocument()
    // Collapsed rows keep detail data out of the row until it expands (#7827).
    expect(within(sagaCard).queryByText('3 issues remaining')).not.toBeInTheDocument()
    await app.perform('expand Saga details', () => {
      fireEvent.click(within(sagaCard).getByRole('button', { name: 'Show details for Saga' }))
    })
    expect(within(sagaCard).getByText('3 issues remaining')).toBeInTheDocument()
    expect(within(sagaCard).getByText('2012')).toBeInTheDocument()
    expect(within(sagaCard).getByText('Vol. 1')).toBeInTheDocument()
    expect(within(sagaCard).getByText('Image Comics')).toBeInTheDocument()
    expect(screen.getByAltText('Cover for Saga #5')).toHaveAttribute(
      'src', 'https://covers.example.test/saga-5.jpg',
    )
    expect(screen.getByTestId('queue-thread-series-cover-placeholder')).toHaveAttribute(
      'aria-label', 'No cover for Paper Girls #1',
    )
    expect(within(paperCard).getByText('#2')).toBeInTheDocument()
    expect(within(paperCard).getByText('Next #1')).toBeInTheDocument()

    // Maintenance state expands in place without another request.
    const maintenanceMark = app.ledger.mark()
    await app.perform('expand Saga maintenance', () => {
      fireEvent.click(within(sagaCard).getByRole('button', { name: 'Show 1 matching comic' }))
    })
    expect(app.rows(app.ledger.since(maintenanceMark))).toEqual([])
    expect(screen.getByTestId('queue-maintenance-issues')).toHaveTextContent('1 matching issue')
    expect(screen.getByText('Matched to ComicVine, but no usable cover is stored')).toBeInTheDocument()

    // Paper Girls is blocked on Saga #5: boundary summary, named requirement,
    // the editor link, and the recovery action all render from the one batch.
    expect(within(paperCard).getByText('Blocked')).toBeInTheDocument()
    const blockedMark = app.ledger.mark()
    await app.perform('expand Paper Girls details', () => {
      fireEvent.click(within(paperCard).getByRole('button', { name: 'Show details for Paper Girls' }))
    })
    const blockedRequests = app.ledger.since(blockedMark)
    // Expanding the blocked row asks for its one recovery issue card, bounded
    // well under the server 200-id ceiling.
    expect(app.rows(blockedRequests)).toEqual(['POST /api/v2/issues/cards x1'])
    expectBody(blockedRequests, 'POST /api/v2/issues/cards', { issue_ids: [401] })
    expect(responseBytesByRow(blockedRequests)).toEqual({ 'POST /api/v2/issues/cards': 472 })
    const blockedDetail = screen.getByTestId('queue-thread-blocked-detail')
    expect(blockedDetail).toHaveTextContent('Paper Girls #1 waits for Saga #5')
    expect(blockedDetail).toHaveTextContent('Read Saga #5 first.')
    expect(screen.getByTestId('recovery-edit-blocked-prerequisite')).toHaveTextContent(
      'Edit blocked reading step',
    )
    // Its partial mapping surfaces the Map-series repair entry.
    expect(within(paperCard).getByTestId('queue-mapping-health-indicator')).toHaveTextContent('1 of 3 matched')
    expect(within(paperCard).getByRole('button', { name: 'Match series' })).toBeInTheDocument()

    // Finished series: a bounded first page, then one cursor continuation.
    expect(screen.getByText('Finished Series')).toBeInTheDocument()
    expect(screen.getByText('1 finished series loaded, more available')).toBeInTheDocument()
    await app.perform('expand finished series', () => {
      fireEvent.click(screen.getByRole('button', { name: 'Show Finished (1+)' }))
    })
    expect(screen.getByText('Finished Saga')).toBeInTheDocument()

    const loadMore = app.ledger.mark()
    await app.perform('load more finished series', () => {
      fireEvent.click(screen.getByRole('button', { name: 'Load more finished series' }))
    })
    expect(app.rows(app.ledger.since(loadMore))).toEqual([
      `GET /api/v2/threads?collection=completed&page_size=${COMPLETED_PAGE_SIZE}&page_token=completed-cursor-1&sort=created x1`,
    ])
    expect(responseBytesByRow(app.ledger.since(loadMore))).toEqual({
      [`GET /api/v2/threads?collection=completed&page_size=${COMPLETED_PAGE_SIZE}&page_token=completed-cursor-1&sort=created`]: 404,
    })
    expect(screen.getByText('2 finished series loaded')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Load more finished series' })).not.toBeInTheDocument()
    const finishedList = document.getElementById('completed-thread-list')
    expect(finishedList?.textContent?.indexOf('Finished Saga')).toBeLessThan(
      finishedList?.textContent?.indexOf('Second Finished Saga') ?? -1,
    )

    // Removed series keep their history note and restore actions.
    expect(screen.getByText('Removed from My Comics')).toBeInTheDocument()
    expect(screen.getByText('1 series kept out of My Comics with history intact')).toBeInTheDocument()
    await app.perform('expand removed series', () => {
      fireEvent.click(screen.getByRole('button', { name: 'Show Removed (1)' }))
    })
    const excludedSection = screen.getByTestId('excluded-threads-section')
    expect(within(excludedSection).getByText('Fixture Reading List')).toBeInTheDocument()
    expect(screen.getByText(/shown here \(Restore All restores the whole group\)/)).toBeInTheDocument()
    expect(screen.getByText('Excluded Saga')).toBeInTheDocument()
    expect(screen.getByText('4 unread preserved')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Restore Excluded Saga to My Comics' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Restore all series removed with Fixture Reading List' })).toBeInTheDocument()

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
        'GET /api/v2/issues/401/affinity': () => ({ data: affinityInsufficientHistory(401) }),
        'GET /api/v2/comicvine/issues/401/identity': () => ({ data: null }),
        'POST /api/v2/roll/offer': () => ({
          data: {
            thread_id: 45, id: 45, title: 'Paper Girls', issues_remaining: 3, queue_position: 2,
            total_issues: 3, reading_progress: '0%', issue_id: 402, issue_number: '1',
            next_issue_id: 402, next_issue_number: '1', die_size: 20, result: 2, offset: 0, snoozed_count: 0,
          },
        }),
        'GET /api/v2/roll/read-next': () => ({ data: { destination: null } }),
      }),
    })
    await app.settle()
    expectNoForbiddenRows(app.rows())

    expect(app.rows().filter(row => row.includes('/affinity'))).toEqual(['GET /api/v2/issues/401/affinity x1'])
    const rate = app.ledger.mark()
    // #7751: the rating starts at the 3.5 floor, so Save is already enabled;
    // the change still exercises an explicit reader pick before the write.
    fireEvent.change(screen.getByRole('slider', { name: /rating from 0.5 to 5.0/i }), {
      target: { value: '3' },
    })
    await app.perform('mark read and save', () => {
      fireEvent.click(screen.getByRole('button', { name: /mark read/i }))
    })
    await app.settle()
    const rateRows = app.rows(app.ledger.since(rate))
    // No eligible-issue-ids row here is the spec-compliant outcome (#7492 as
    // narrowed): at most one pool fetch per roll, and only after the result is
    // visible; zero is correct when the response already carries a fresh pool
    // version (#7496 v1 spec, #7501 owns that version). The rating hook still
    // refreshes the canonical pool key on the app query client, and the
    // committed-pool projection withholds any read fetched before that write;
    // this harness mounts the app on its own QueryClient, so the row that used
    // to appear here was the snooze-variant key remount #7492 removed, not a
    // freshness guarantee. Keep the row set pinned as-is rather than adding a
    // fetch just to satisfy a count.
    expect(rateRows).toEqual([
      'GET /api/v2/roll/read-next?rated_issue_id=401 x1',
      'GET /api/v2/roll/tagFilters x1',
      'GET /api/v2/tags?search=physical x1',
      'PATCH /api/v2/issues/401 x1',
    ])
    expect(rateRows.some((row) => row.startsWith('GET /api/v2/threads'))).toBe(false)
    expect(rateRows.some((row) => row.includes('threads:batchGet'))).toBe(false)
    expectNoForbiddenRows(rateRows)
    // Measured response bytes for those four rows: the spec-justified removal
    // of the 112-byte eligible read lowers the budget from 595 to 483, and the
    // snoozed-series batch read is absent because no series is snoozed. The
    // Just Rated popup reads its canonical Read Next destination for the rated
    // issue (#8337); that single null-destination response adds 20 bytes.
    expect(totalResponseBytes(app.ledger.since(rate))).toBe(424)

    const roll = app.ledger.mark()
    await app.perform('roll the dice', () => {
      fireEvent.click(screen.getByRole('button', { name: /^Roll the d(?:4|6|8|10|12|20)$/ }))
    })
    await app.settle()
    expect(app.rows(app.ledger.since(roll))).toEqual(['POST /api/v2/roll/offer x1'])
    expect(app.ledger.unhandled()).toEqual([])
  })
})
