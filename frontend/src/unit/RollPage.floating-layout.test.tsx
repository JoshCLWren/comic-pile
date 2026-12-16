/**
 * Issue #7235: Roll last-read summary layout regression.
 *
 * The last-read summary must float over the Roll workspace instead of
 * participating in its layout, so the stage and die bounds are unchanged
 * whether the summary is shown, dismissed, or replaced by the post-rate
 * fallback. These assertions encode rendered structure rather than pixels:
 * the summary is portaled outside `roll-workspace`, and the die remains inside
 * it in every state.
 */
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import RollPage from '../pages/RollPage'
import { ToastProvider } from '../contexts/ToastProvider'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { AuthContext, type AuthContextValue } from '../contexts/AuthContext'
import { cast } from '../utils/cast'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import type { RateResponsePayload } from '../types'
import { writeRollSnoozes } from '../services/api-roll'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'

let restoreMediaQuery: () => void
let restoreRect: () => void

/** jsdom has no layout engine; the floating panel reports its inline position and a stable size. */
function installPanelRect() {
  return vi
    .spyOn(HTMLElement.prototype, 'getBoundingClientRect')
    .mockImplementation(function (this: unknown) {
      const element = this instanceof HTMLElement ? this : null
      const isPanel = element?.getAttribute('role') === 'region'
      const left = isPanel && element.style.left ? Number.parseFloat(element.style.left) : isPanel ? 300 : 0
      const top = isPanel && element.style.top ? Number.parseFloat(element.style.top) : isPanel ? 100 : 0
      const width = isPanel ? 480 : 32
      const height = isPanel ? 320 : 32
      // SAFETY: the mock supplies the DOMRect fields the floating position
      // code reads (x/y/left/top/width/height/right/bottom/toJSON).
      return {
        x: left,
        y: top,
        left,
        top,
        width,
        height,
        right: left + width,
        bottom: top + height,
        toJSON: () => ({}),
      } as DOMRect
    })
}

/** The floating panel positions on desktop (md+); phones keep a compact sheet. */
function installDesktopMediaQuery() {
  const original = Object.getOwnPropertyDescriptor(window, 'matchMedia')
  Object.defineProperty(window, 'matchMedia', {
    configurable: true,
    writable: true,
    value: (query: string) => ({
      matches: query.includes('min-width: 768px'),
      media: query,
      onchange: null,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      addListener: vi.fn(),
      removeListener: vi.fn(),
      dispatchEvent: vi.fn(),
    }),
  })
  return () => {
    if (original) Object.defineProperty(window, 'matchMedia', original)
    else Reflect.deleteProperty(window, 'matchMedia')
  }
}

const AUTH_VALUE = cast<AuthContextValue>({
  authState: { status: 'authenticated', isLoading: false, user: { id: 1 } },
  isAuthenticated: true,
  isLoading: false,
  user: { id: 1 },
})

const cachedLastRead: RateResponsePayload = {
  id: 1,
  title: 'Saga',
  issues_remaining: 3,
  total_issues: 10,
  queue_position: 1,
  status: 'active',
  is_blocked: false,
  blocking_reasons: [],
  last_activity_at: '2024-05-01T10:20:00Z',
  last_rating: 4,
  notes: null,
  is_test: false,
  created_at: '2024-05-01T00:00:00Z',
  roll_reconciliation: {
    last_read: {
      issue_id: 10,
      issue_number: '4',
      read_at: '2024-05-01T10:20:00Z',
      thread_id: 1,
      thread_title: 'Saga',
    },
  },
}

let transport: ReadingListTransport
let servedCards: Array<{
  issue_id: number
  thread_id: number
  thread_title: string
  issue_number: string
  has_confirmed_identity: boolean
  mapping_state: string
  status: string
  cover_image_url?: string | null
}>

function renderRollPage() {
  return render(
    <MemoryRouter>
      <AuthContext.Provider value={AUTH_VALUE}>
        <ToastProvider>
          <BugReportRestoreProvider>
            <RollPage />
          </BugReportRestoreProvider>
        </ToastProvider>
      </AuthContext.Provider>
    </MemoryRouter>,
  )
}

beforeEach(() => {
  localStorage.clear()
  writeRollSnoozes([])
  servedCards = [
    {
      issue_id: 10,
      thread_id: 1,
      thread_title: 'Saga',
      issue_number: '4',
      has_confirmed_identity: false,
      mapping_state: 'unmapped',
      status: 'unread',
    },
  ]
  const handlers: HandlerMap = {
    'GET /api/v2/roll/die-state': () => ({
      data: { die: 6, ladder: [2, 4, 6, 8, 10, 12, 20], default_die: 6, last_roll: null },
    }),
    'GET /api/v2/roll/eligible-issue-ids': () => ({
      data: {
        die: 6,
        thread_ids: [1],
        issue_ids: [10],
        pool_reason: 'ready',
        graph_status: 'ok',
        face_plan: {
          die: 6,
          comic_count: 1,
          requires_roll: false,
          resolving_faces: [1],
          faces: [{ number: 1, kind: 'comic', thread_id: 1, issue_id: 10 }],
        },
      },
    }),
    'POST /api/v2/issues/cards': () => ({ data: { items: servedCards } }),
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
      data: { threads: [], next_page_token: null, total_count: 0, active_count: 0, filtered_count: 0 },
    }),
    'POST /api/v2/threads:batchGet': (request) => {
      const body = jsonBody<{ thread_ids: number[] }>(request)
      return {
        data: {
          threads: body.thread_ids.includes(1)
            ? [{ id: 1, title: 'Saga', series_cover_image_url: null }]
            : [],
        },
      }
    },
    'GET /api/v2/reading-mode': () => ({
      data: { bandwidth: null, intent: null, source: null, suggested: false },
    }),
    'GET /api/v2/tags': () => ({ data: { tags: [] } }),
    'GET /api/v2/issues/10/affinity': () => ({ data: { history: [], scores: [] } }),
    'GET /api/v2/issues/10/reader-context': () => ({ data: null }),
    'GET /api/v2/issues/10/comicvine': () => ({ data: null }),
    'GET /api/v2/comicvine/issues/10/identity': () => ({
      data: {
        issue_id: 10,
        thread_id: 1,
        thread_title: 'Saga',
        has_confirmed_identity: false,
        comicvine_issue_id: null,
        confirmed_mappings: [],
        candidate_mappings: [],
        has_unresolved: false,
      },
    }),
    'GET /api/v2/tags/effective/issues/10': () => ({
      data: { target_type: 'issue', target_id: 10, direct_tags: [], effective_tags: [] },
    }),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  expect(unhandled).toEqual([])
})

describe('Roll last-read summary floating layout (#7235)', () => {
  it('ports the summary out of the workspace so the stage and die keep their bounds', async () => {
    queryClient.setQueryData(queryKeys.roll.lastRead(), cachedLastRead)
    renderRollPage()

    await waitFor(() =>
      expect(document.body.querySelector('[data-testid="last-read-floating-panel"]')).not.toBeNull(),
    )

    const workspace = screen.getByTestId('roll-workspace')
    const die = screen.getByTestId('main-die-3d')

    // The die lives inside the workspace.
    expect(workspace.contains(die)).toBe(true)

    // The floating summary is portaled out of the workspace: it cannot push
    // the stage down or resize the die.
    const panel = document.body.querySelector('[data-testid="last-read-floating-panel"]')
    expect(panel).not.toBeNull()
    expect(workspace.contains(panel!)).toBe(false)
    expect(document.body.querySelector('[data-testid="last-read-strip"]')).not.toBeNull()
  })

  it('dismissing the summary removes it without moving the workspace or die', async () => {
    const user = userEvent.setup()
    queryClient.setQueryData(queryKeys.roll.lastRead(), cachedLastRead)
    renderRollPage()

    await waitFor(() =>
      expect(document.body.querySelector('[data-testid="last-read-floating-panel"]')).not.toBeNull(),
    )

    const workspace = screen.getByTestId('roll-workspace')
    const die = screen.getByTestId('main-die-3d')
    expect(workspace.contains(die)).toBe(true)

    await user.click(screen.getByRole('button', { name: 'Dismiss last read' }))

    await waitFor(() =>
      expect(document.body.querySelector('[data-testid="last-read-floating-panel"]')).toBeNull(),
    )
    // The workspace and die remain in place after dismissal.
    expect(screen.getByTestId('roll-workspace')).toBe(workspace)
    expect(workspace.contains(die)).toBe(true)
    expect(screen.getByTestId('main-die-3d')).toBe(die)
  })

  it('keeps the die reachable for rolling while the summary is open', async () => {
    queryClient.setQueryData(queryKeys.roll.lastRead(), cachedLastRead)
    renderRollPage()

    await waitFor(() =>
      expect(document.body.querySelector('[data-testid="last-read-floating-panel"]')).not.toBeNull(),
    )

    // The summary is open but the roll control is still present.
    expect(screen.getByTestId('main-die-3d')).toBeInTheDocument()
    const die = screen.getByTestId('main-die-3d')
    expect(die).not.toBeDisabled()
    fireEvent.click(die)
  })

  it('drags the summary panel without changing the workspace or die containment', async () => {
    // The drag handle only works on the desktop band, so pin md+ and give
    // the portaled panel a stable jsdom box.
    const restoreMediaQuery = installDesktopMediaQuery()
    const restoreRect = installPanelRect()
    try {
      queryClient.setQueryData(queryKeys.roll.lastRead(), cachedLastRead)
      renderRollPage()

      await waitFor(() =>
        expect(document.body.querySelector('[data-testid="last-read-floating-panel"]')).not.toBeNull(),
      )
      await waitFor(() => {
        const panel = screen.getByTestId('last-read-floating-panel')
        expect(panel).toHaveStyle({ left: '300px', top: '100px' })
      })

      const workspace = screen.getByTestId('roll-workspace')
      const die = screen.getByTestId('main-die-3d')
      const panel = screen.getByTestId('last-read-floating-panel')
      expect(workspace.contains(panel)).toBe(false)
      expect(workspace.contains(die)).toBe(true)

      const handle = screen.getByTestId('floating-panel-handle')
      fireEvent.pointerDown(handle, { pointerId: 1, button: 0, clientX: 400, clientY: 150 })
      fireEvent.pointerMove(handle, { pointerId: 1, clientX: 500, clientY: 250 })
      fireEvent.pointerUp(handle, { pointerId: 1 })

      // The panel moved by the drag delta but stays in the viewport, and the
      // workspace and die containment is unchanged.
      await waitFor(() => expect(panel).toHaveStyle({ left: '400px', top: '200px' }))
      expect(Number(panel.style.left.replace('px', ''))).toBeGreaterThanOrEqual(8)
      expect(Number(panel.style.top.replace('px', ''))).toBeGreaterThanOrEqual(8)
      expect(workspace.contains(panel)).toBe(false)
      expect(workspace.contains(die)).toBe(true)
    } finally {
      restoreRect()
      restoreMediaQuery()
    }
  })
})
