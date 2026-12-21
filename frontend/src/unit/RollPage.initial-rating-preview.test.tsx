import { fireEvent, render, screen } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import RollPage from '../pages/RollPage'
import { ToastProvider } from '../contexts/ToastProvider'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { AuthContext, type AuthContextValue } from '../contexts/AuthContext'
import { cast } from '../utils/cast'
import { writeRollPendingSelection } from '../state/rollPendingSelection'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'

// Emulates a pending roll for a d8 current die: the browser-owned pending
// selection (seeded in beforeEach, #6493) hydrates the rating view with no
// picked rating on first paint (#7506). The scoped die-state read is served
// over the real transport double, so the projection derives from the real die
// ladder.

let transport: ReadingListTransport

// SAFETY: the Roll page only reads the signed-in user id from auth (to
// partition the browser-owned pending selection, #6493); the cast supplies
// the full context shape around that id.
const AUTH_VALUE = cast<AuthContextValue>({
  authState: { status: 'authenticated', isLoading: false, user: { id: 1 } },
  isAuthenticated: true,
  isLoading: false,
  user: { id: 1 },
})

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
  writeRollPendingSelection(1, {
    threadId: 1,
    issueId: null,
    title: 'Annihilation: Super-Skrull',
    issuesRemaining: 6,
    queuePosition: 2,
    totalIssues: 12,
    readingProgress: 'in_progress',
    issueNumber: '1',
    nextIssueNumber: '2',
  })
  const handlers: HandlerMap = {
    'GET /api/v2/roll/die-state': () => ({
      data: { die: 8, ladder: [2, 4, 6, 8, 10, 12, 20], default_die: 6, last_roll: null },
    }),
    'GET /api/v2/roll/eligible-issue-ids': () => ({
      data: {
        die: 8,
        thread_ids: [],
        issue_ids: [],
        pool_reason: 'ready',
        graph_status: 'ok',
        face_plan: { die: 8, comic_count: 0, requires_roll: false, resolving_faces: [], faces: [] },
      },
    }),
    'GET /api/v2/roll/tagFilters': () => ({
      data: { active: false, include_tags: [], exclude_tags: [], include_mode: 'any' },
    }),
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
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

describe('RollPage initial rating preview (issue #2533 regression)', () => {
  it('starts empty: no projected die change, no value, and a disabled Save', async () => {
    renderRollPage()

    expect(await screen.findByText('d8 → d8')).toBeInTheDocument()
    expect(screen.queryByText('d8 → d10')).not.toBeInTheDocument()
    expect(screen.queryByTestId('roll-footer')).not.toBeInTheDocument()
    expect(screen.queryByText('Enjoy the next adventure.')).not.toBeInTheDocument()
    expect(screen.queryByText('Read more comics.')).not.toBeInTheDocument()
    expect(screen.queryByText('Your collection. New discoveries. Greater stories.')).not.toBeInTheDocument()
    expect(screen.getByText('Pick a rating first.')).toBeInTheDocument()
    expect(screen.queryByText('3.0')).not.toBeInTheDocument()
    expect(screen.getByTestId('save-and-continue')).toBeDisabled()

    const slider = screen.getByRole('slider', { name: /rating from 0.5 to 5.0/i })
    // The range keeps a keyboard seed at the liked line, but nothing reads as
    // picked until the reader moves it.
    expect(slider).toHaveValue('4')
    expect(slider).toHaveAttribute('aria-valuetext', 'No rating yet')
  })

  it('keeps the correct projection after the slider is nudged and returned to 3.0', async () => {
    renderRollPage()

    expect(await screen.findByText('d8 → d8')).toBeInTheDocument()

    const slider = screen.getByRole('slider', { name: /rating from 0.5 to 5.0/i })
    fireEvent.change(slider, {
      target: { value: '4.0' },
    })
    expect(screen.getByText('d8 → d6')).toBeInTheDocument()
    expect(screen.queryByText('More focused next roll')).not.toBeInTheDocument()
    expect(screen.getByText('Moves this series to the front of the queue.')).toBeInTheDocument()
    expect(screen.getByTestId('save-and-continue')).toBeEnabled()

    fireEvent.change(slider, {
      target: { value: '3.0' },
    })

    expect(screen.getByText('d8 → d10')).toBeInTheDocument()
    expect(screen.queryByText('Die stays the same')).not.toBeInTheDocument()
    expect(screen.queryByText('More variety next roll')).not.toBeInTheDocument()
    expect(screen.getByText('Moves this series beyond the next roll range.')).toBeInTheDocument()
  })
})
