/**
 * #6029: the rendered Roll surfaces (header die, in-play count, board and
 * mobile gallery faces) must agree with the committed die and the committed
 * pool, using the issue's deterministic example: ordered series 1-12, series 1
 * passed by Roll Again (so it is in the browser snooze cookie).
 *
 * The server builds the scoped eligible ids from the
 * same committed die and cookie; the page must render exactly that window,
 * including replenished faces, never a preview of the next reroll or a d6
 * fallback when a scoped read fails after a successful write.
 *
 * The transport double mirrors that server: the eligible handler reads the
 * snoozed ids the real page sends from its snooze cookie and returns the
 * committed window for the served die.
 */
import { fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import RollPage from '../pages/RollPage'
import { ToastProvider } from '../contexts/ToastProvider'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { writeRollSnoozes } from '../services/api-roll'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'

class FakeMediaQueryList extends EventTarget implements MediaQueryList {
  onchange: MediaQueryList['onchange'] = null
  constructor(
    public matches: boolean,
    readonly media: string,
  ) {
    super()
  }
  addListener(): void {}
  removeListener(): void {}
}

/** Viewport boundary double: the real responsive hook reads matchMedia. */
function stubViewport(isMobile: boolean): void {
  vi.stubGlobal(
    'matchMedia',
    vi.fn((query: string) => {
      const matches = query.includes('max-width: 767px')
        ? isMobile
        : query.includes('min-width: 1024px')
          ? !isMobile
          : false
      return new FakeMediaQueryList(matches, query)
    }),
  )
}

const LADDER = [2, 4, 6, 8, 10, 12, 20]
const SERIES = Array.from({ length: 24 }, (_, index) => ({
  id: index + 1,
  title: `Series ${index + 1}`,
  issue_id: (index + 1) * 100,
  issue_number: '1',
}))

/** The committed pool for `die` with series 1 snoozed: exclude snoozes, then take `die`. */
function committedPool(die: number) {
  return SERIES.filter((thread) => thread.id !== 1).slice(0, die)
}

let transport: ReadingListTransport
let servedDie = 6
let eligibleFails = false

function facePlan(die: number, pool: typeof SERIES) {
  const faces: Array<{ number: number; kind: 'comic'; thread_id: number; issue_id: number } | { number: number; kind: 'roll_again' }> = pool.map((thread, index) => ({
    number: index + 1,
    kind: 'comic' as const,
    thread_id: thread.id,
    issue_id: thread.issue_id,
  }))
  if (pool.length >= 2) {
    for (let number = pool.length + 1; number <= die; number += 1) {
      faces.push({ number, kind: 'roll_again' as const })
    }
  }
  return {
    die,
    comic_count: pool.length,
    requires_roll: pool.length >= 2,
    resolving_faces: pool.map((_, index) => index + 1),
    faces,
  }
}

function renderedFaces(): string[] {
  // Eligible faces live in the candidate picker after the board retirement
  // (#6045); open it lazily once the committed pool has rendered.
  const trigger = screen.queryByTestId('roll-candidates-trigger')
  if (trigger != null && !trigger.hasAttribute('disabled') && !screen.queryByTestId('roll-candidates-dialog')) {
    fireEvent.click(trigger)
  }
  return screen
    .getAllByLabelText(/^Die face \d+: Series \d+/)
    .map((face) => /Series \d+/.exec(face.getAttribute('aria-label') ?? '')?.[0] ?? '')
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
  servedDie = 6
  eligibleFails = false
  writeRollSnoozes([])
  const handlers: HandlerMap = {
    'GET /api/v2/roll/die-state': () => ({
      data: { die: servedDie, ladder: LADDER, default_die: 6, last_roll: null },
    }),
    'GET /api/v2/roll/eligible-issue-ids': (request) => {
      if (eligibleFails) return { status: 500, data: { detail: 'eligible-issue-ids unavailable' } }
      const snoozed = (request.query.snoozed?.[0] ?? '')
        .split(',')
        .filter(Boolean)
        .map(Number)
      const pool = SERIES.filter((thread) => !snoozed.includes(thread.id)).slice(0, servedDie)
      return {
        data: {
          die: servedDie,
          thread_ids: pool.map((thread) => thread.id),
          issue_ids: pool.map((thread) => thread.issue_id),
          pool_reason: 'ready',
          graph_status: 'ok',
          face_plan: facePlan(servedDie, pool),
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
            thread_title: `Series ${issueId / 100}`,
            issue_number: '1',
          })),
        },
      }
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
        threads: SERIES,
        next_page_token: null,
        total_count: SERIES.length,
        active_count: SERIES.length,
        filtered_count: SERIES.length,
      },
    }),
    'POST /api/v2/threads:batchGet': (request) => {
      const body = jsonBody<{ thread_ids: number[] }>(request)
      return {
        data: {
          threads: SERIES.filter((thread) => body.thread_ids.includes(thread.id)).map((thread) => ({
            id: thread.id,
            title: thread.title,
            series_cover_image_url: null,
          })),
        },
      }
    },
    'GET /api/v2/reading-mode': () => ({
      data: { bandwidth: null, intent: null, source: null, suggested: false },
    }),
    'GET /api/v2/tags': () => ({ data: { tags: [] } }),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.unstubAllGlobals()
  expect(unhandled).toEqual([])
})

describe.each([
  ['desktop board', false],
  ['mobile gallery', true],
])('committed Roll pool on the %s (#6029)', (_surface, isMobile) => {
  beforeEach(() => {
    stubViewport(isMobile)
    writeRollSnoozes([1])
  })

  it.each([
    // [committed die, in play]: the issue's table after Roll Again passed series 1.
    [2, 2],
    [4, 4],
    [6, 6],
    [8, 8],
    [10, 10],
    [12, 12],
    [20, 20],
  ])('d%i shows the committed window without the snoozed series (%i in play)', async (die, inPlay) => {
    servedDie = die
    const pool = committedPool(die)

    renderRollPage()

    expect(
      await screen.findByRole('button', { name: new RegExp(`^current die d${die}$`, 'i') }),
    ).toBeInTheDocument()
    expect(await screen.findByText(`${inPlay} comics in this roll`)).toBeInTheDocument()
    await waitFor(() => expect(renderedFaces()).toEqual(pool.map((thread) => thread.title)))
    const faces = renderedFaces()
    expect(faces).not.toContain('Series 1')
    // The next eligible rank replenishes the final face.
    expect(faces[die - 1]).toBe(`Series ${die + 1}`)
  })

  it('keeps the committed die and withholds the pool when the scoped eligible read fails after a write', async () => {
    servedDie = 8
    eligibleFails = true

    renderRollPage()

    expect(await screen.findByRole('button', { name: /^current die d8$/i })).toBeInTheDocument()
    expect(await screen.findByTestId('roll-pool-unavailable')).toBeInTheDocument()
    expect(screen.queryByText(/comics? in this roll$/)).not.toBeInTheDocument()
  })
})
