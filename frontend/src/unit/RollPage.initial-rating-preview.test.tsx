import { act, fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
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
// selection (seeded in beforeEach, #6493) hydrates the rating view at the 3.5
// prediction floor on first paint (#7751). The scoped die-state read is served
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

/** A ready affinity payload for the exact issue. */
function affinityReady(issueId: number, estimate: number) {
  return {
    issue_id: issueId,
    status: 'ready',
    estimate,
    personal_mean: 4.25,
    model: 'personal_mean',
    single_namespace: null,
    history_rows: 4,
    ignored_rows: 0,
    matching_evidence_issues: 3,
    known_feature_count: 0,
    target_feature_count: 0,
    coverage: 0,
    matched_display_labels: [],
    coefficients: [],
    contributions: [],
    feature_groups: [],
  }
}

/** Seed the pending read for an exact issue so the rating area requests its prediction. */
function seedPendingIssue(issueId: number) {
  writeRollPendingSelection(1, {
    threadId: 1,
    issueId,
    title: 'Annihilation: Super-Skrull',
    issuesRemaining: 6,
    queuePosition: 2,
    totalIssues: 12,
    readingProgress: 'in_progress',
    issueNumber: '1',
    nextIssueNumber: '2',
  })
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
  // Exact-issue reads a seeded pending issue mounts; the default selection has
  // no issue id, so these only run in the prediction tests below.
  for (const issueId of [101, 102]) {
    transport.handlers[`GET /api/v2/issues/${issueId}/comicvine`] = () => ({ data: null })
    transport.handlers[`GET /api/v2/tags/effective/issues/${issueId}`] = () => ({
      data: { target_type: 'issue', target_id: issueId, direct_tags: [], effective_tags: [] },
    })
    transport.handlers[`GET /api/v2/comicvine/issues/${issueId}/identity`] = () => ({
      data: {
        issue_id: issueId,
        thread_id: 1,
        thread_title: 'Annihilation: Super-Skrull',
        has_confirmed_identity: false,
        comicvine_issue_id: null,
        confirmed_mappings: [],
        candidate_mappings: [],
        has_unresolved: false,
      },
    })
  }
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  expect(unhandled).toEqual([])
})

describe('RollPage initial rating preview (issue #2533 regression)', () => {
  it('starts at the 3.5 floor with a projected die change and an enabled Save', async () => {
    renderRollPage()

    expect(await screen.findByText('d8 → d10')).toBeInTheDocument()
    expect(screen.queryByText('d8 → d8')).not.toBeInTheDocument()
    expect(screen.queryByTestId('roll-footer')).not.toBeInTheDocument()
    expect(screen.queryByText('Enjoy the next adventure.')).not.toBeInTheDocument()
    expect(screen.queryByText('Read more comics.')).not.toBeInTheDocument()
    expect(screen.queryByText('Your collection. New discoveries. Greater stories.')).not.toBeInTheDocument()
    expect(screen.getByText('Moves this series beyond the next roll range.')).toBeInTheDocument()
    expect(screen.getByText('3.5')).toBeInTheDocument()
    expect(screen.getByTestId('save-and-continue')).toBeEnabled()

    const slider = screen.getByRole('slider', { name: /rating from 0.5 to 5.0/i })
    // The rating always starts at a real value, never empty (#7751).
    expect(slider).toHaveValue('3.5')
    expect(slider).not.toHaveAttribute('aria-valuetext')
  })

  it('keeps the correct projection after the slider is nudged and returned to 3.0', async () => {
    renderRollPage()

    expect(await screen.findByText('d8 → d10')).toBeInTheDocument()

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

  it('starts at the prediction and shows it inside the rating area', async () => {
    seedPendingIssue(101)
    transport.handlers['GET /api/v2/issues/101/affinity'] = () => ({ data: affinityReady(101, 4.36) })

    renderRollPage()

    const panel = await screen.findByTestId('issue-affinity-panel')
    await waitFor(() => expect(panel).toHaveTextContent('4.5 / 5'))
    expect(within(screen.getByTestId('decision-card')).getByTestId('issue-affinity-panel')).toBe(panel)
    // 4.36 lands on the half-step rating scale as 4.5.
    expect(document.getElementById('rating-value')).toHaveTextContent('4.5')
  })

  it('never lets a late prediction overwrite a reader pick', async () => {
    seedPendingIssue(102)
    let release: (() => void) | null = null
    transport.handlers['GET /api/v2/issues/102/affinity'] = () => new Promise((resolve) => {
      release = () => resolve({ data: affinityReady(102, 4.36) })
    })

    renderRollPage()

    await waitFor(() => expect(release).toBeTypeOf('function'))
    expect(document.getElementById('rating-value')).toHaveTextContent('3.5')
    fireEvent.change(screen.getByRole('slider', { name: /rating from 0.5 to 5.0/i }), {
      target: { value: '2.0' },
    })

    await act(async () => {
      release?.()
      await Promise.resolve()
    })
    await waitFor(() => expect(screen.getByTestId('issue-affinity-panel')).toHaveTextContent('4.5 / 5'))
    expect(document.getElementById('rating-value')).toHaveTextContent('2.0')
  })
})
