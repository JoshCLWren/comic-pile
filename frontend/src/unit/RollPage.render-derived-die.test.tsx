/**
 * Issue #4768: the Roll die must be derived during render from the scoped
 * die-state query (single source of truth), never copied into page state by a
 * `useEffect` from bootstrap/server data (#4352 follow-up audit).
 *
 * The behavioral cases render the real `RollPage` inside a Profiler that
 * records the die-size trigger's accessible name on every commit that
 * renders it. An effect-synced die starts from a local fallback (d6) and
 * only reaches the server die in a post-effect commit, so the first
 * recorded name would be the fallback; render derivation records the
 * server die on the very first committed pass.
 *
 * The scoped die-state read is served over the real transport double;
 * seeding the query cache mirrors a committed write landing before the
 * query refetch, which is how the page sees the server die on pass one.
 */
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { Profiler } from 'react'
import { render, screen, waitFor } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import RollPage from '../pages/RollPage'
import { ToastProvider } from '../contexts/ToastProvider'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { writeRollSnoozes } from '../services/api-roll'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'

const LADDER = [2, 4, 6, 8, 10, 12, 20]

/** Accessible names of the die-size trigger observed on each committed pass. */
const headerDieLabels: string[] = []

function recordHeaderDie(): void {
  const label = document
    .querySelector('[data-testid="roll-die-size-trigger"]')
    ?.getAttribute('aria-label')
  if (label) headerDieLabels.push(label)
}

type DieMode = 'serve' | 'hold' | 'fail'

let transport: ReadingListTransport
let dieMode: DieMode
let servedDie: number

function renderRollPage() {
  return render(
    <Profiler id="roll-header-die" onRender={recordHeaderDie}>
      <MemoryRouter>
        <ToastProvider>
          <BugReportRestoreProvider>
            <RollPage />
          </BugReportRestoreProvider>
        </ToastProvider>
      </MemoryRouter>
    </Profiler>,
  )
}

beforeEach(() => {
  headerDieLabels.length = 0
  writeRollSnoozes([])
  dieMode = 'serve'
  servedDie = 20
  const handlers: HandlerMap = {
    'GET /api/v2/roll/die-state': () => {
      if (dieMode === 'hold') return new Promise(() => {})
      if (dieMode === 'fail') return { status: 500, data: { detail: 'die-state unavailable' } }
      return { data: { die: servedDie, ladder: LADDER, default_die: 6, last_roll: null } }
    },
    'GET /api/v2/roll/eligible-issue-ids': () => ({
      data: {
        die: servedDie,
        thread_ids: [1],
        issue_ids: [101],
        pool_reason: 'ready',
        graph_status: 'ok',
        face_plan: {
          die: servedDie,
          comic_count: 1,
          requires_roll: false,
          resolving_faces: [1],
          faces: [{ number: 1, kind: 'comic', thread_id: 1, issue_id: 101 }],
        },
      },
    }),
    'POST /api/v2/issues/cards': () => ({
      data: {
        items: [{
          issue_id: 101,
          thread_id: 1,
          thread_title: 'Saga',
          issue_number: '1',
          status: 'unread',
          mapping_state: 'unmapped',
          has_confirmed_identity: false,
          cover_image_url: null,
        }],
      },
    }),
    'GET /api/v2/threads': () => ({
      data: {
        threads: [{ id: 1, title: 'Saga', status: 'active' }],
        next_page_token: null,
        total_count: 1,
        active_count: 1,
        filtered_count: 1,
      },
    }),
    'POST /api/v2/threads:batchGet': () => ({
      data: { threads: [{ id: 1, title: 'Saga', series_cover_image_url: null }] },
    }),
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
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  expect(unhandled).toEqual([])
})

describe('Roll die is render-derived from scoped die-state (#4768)', () => {
  it('passes the scoped die on the very first render pass, never a fallback (#4768)', async () => {
    // A committed write seeded the cache before this mount; the refetch
    // serves the same d20, so no pass may ever observe the d6 fallback.
    queryClient.setQueryData(queryKeys.roll.dieState(), {
      die: 20, ladder: LADDER, default_die: 6, last_roll: null,
    })

    renderRollPage()

    expect(await screen.findByRole('button', { name: /^current die d20$/i })).toBeInTheDocument()
    await waitFor(() => expect(headerDieLabels.length).toBeGreaterThan(0))
    expect(headerDieLabels).toEqual(headerDieLabels.map(() => 'Current die d20'))
  })

  it('never reads the retired bootstrap current_die/manual_die wire fields (#4768)', async () => {
    // The retired bootstrap die projection is gone from the page entirely:
    // the only die that can reach the header is the scoped d12, on every
    // committed pass that renders the trigger.
    servedDie = 12

    renderRollPage()

    expect(await screen.findByRole('button', { name: /^current die d12$/i })).toBeInTheDocument()
    await waitFor(() => expect(headerDieLabels.length).toBeGreaterThan(0))
    for (const label of headerDieLabels) {
      expect(label).toBe('Current die d12')
    }
  })

  it('derives the d6 default on the first render while the scoped query is unsettled (#4768)', async () => {
    dieMode = 'hold'

    renderRollPage()

    expect(await screen.findByRole('button', { name: /^current die d6$/i })).toBeInTheDocument()
    await waitFor(() => expect(headerDieLabels.length).toBeGreaterThan(0))
    for (const label of headerDieLabels) {
      expect(label).toBe('Current die d6')
    }
  })

  it('keeps the last committed die on the first render when a scoped refetch errored (#6029)', async () => {
    // A failed refetch keeps the cached committed die; showing d6 instead would
    // present a fabricated die as if it were committed.
    queryClient.setQueryData(queryKeys.roll.dieState(), {
      die: 20, ladder: LADDER, default_die: 6, last_roll: null,
    })
    dieMode = 'fail'

    renderRollPage()

    expect(await screen.findByRole('button', { name: /^current die d20$/i })).toBeInTheDocument()
    await waitFor(() => expect(headerDieLabels.length).toBeGreaterThan(0))
    for (const label of headerDieLabels) {
      expect(label).toBe('Current die d20')
    }
  })
})

describe('Roll page state carries no server-die copy (#4768 audit)', () => {
  const SOURCE_ROOT = join(import.meta.dirname, '..')

  // `useRollPageState` may hold only client-owned values (UI toggles, in-flight
  // mutation state, pending-roll hydration). No die state or die setter may
  // exist there.
  const FORBIDDEN_IN_PAGE_STATE = ['currentDie', 'setCurrentDie', 'diceState', 'setDiceState', 'manual_die', 'current_die']

  it('useRollPageState declares no die state (#4768)', () => {
    const source = readFileSync(join(SOURCE_ROOT, 'pages/RollPage/useRollPageState.ts'), 'utf-8')
    const found = FORBIDDEN_IN_PAGE_STATE.filter((pattern) => source.includes(pattern))
    expect(found).toEqual([])
  })
})
