import { affinityInsufficientHistory } from './affinityFixtures'
import { fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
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
import type { IssueCard } from '../services/issueCardsApi'
import type { RateResponsePayload } from '../types'
import { writeRollPendingSelection } from '../state/rollPendingSelection'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'

// SAFETY: the Roll page only reads the signed-in user id from auth (to
// partition the browser-owned pending selection, #6493); the cast supplies
// the full context shape around that id.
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
  last_rating: 2,
  notes: null,
  is_test: false,
  created_at: '2024-05-01T00:00:00Z',
  manual_creator_credits: [],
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
let servedCards: IssueCard[]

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
  // The pending rating view restores from the browser-owned selection
  // (#6493), seeded to match the served Saga thread below.
  writeRollPendingSelection(1, {
    threadId: 1,
    issueId: 10,
    title: 'Saga',
    result: 4,
    issuesRemaining: 2,
    queuePosition: 1,
    totalIssues: 10,
    readingProgress: '25.0%',
    issueNumber: '4',
    nextIssueId: 11,
    nextIssueNumber: '5',
  })
  servedCards = [
    { issue_id: 10, thread_id: 1, thread_title: 'Saga', issue_number: '4', has_confirmed_identity: false, mapping_state: 'unmapped', status: 'unread' },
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
    // The native rating writer; read_event_created stays false so the
    // adapted response carries no last-read reconciliation — the copy
    // prompt (not the seeded strip) is the surface under test, exactly
    // as the retired rate mock returned no roll_reconciliation.
    'PATCH /api/v2/issues/10': () => ({
      data: {
        thread: {
          thread_id: 1,
          issues_remaining: 1,
          status: 'active',
          last_rating: 2,
          reading_progress: '30.0%',
          next_unread_issue_id: 12,
        },
        issue: { issue_id: 10, issue_number: '4', thread_title: 'Saga', read_at: null },
        read_event_created: false,
        die_after: null,
      },
    }),
    'GET /api/v2/roll/tagFilters': () => ({
      data: { active: false, include_tags: [], exclude_tags: [], include_mode: 'any' },
    }),
    // No eligible continuation by default (#8337); the Read Next case
    // overrides this handler with a destination.
    'GET /api/v2/roll/read-next': () => ({ data: { destination: null } }),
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
    'GET /api/v2/issues/10/affinity': () => ({ data: affinityInsufficientHistory(10) }),
    'GET /api/v2/issues/10/reader-context': () => ({ data: null }),
    // An owned issue with no ComicVine mapping answers null intelligence,
    // not a 404 (ComicIdentity precedents); identity is unconfirmed.
    'GET /api/v2/issues/10/comicvine': () => ({ data: null }),
    'GET /api/v2/tags/effective/issues/10': () => ({
      data: { target_type: 'issue', target_id: 10, direct_tags: [], effective_tags: [] },
    }),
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
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  expect(unhandled).toEqual([])
})

describe('RollPage post-rate copy prompt', () => {
  function pickRating(value = '4') {
    // SAFETY: the label query resolves the single rating slider rendered by
    // ComicIssueRatingSlider as an <input>; the assertion exposes the input's
    // value/dataset, which the HTMLElement returned by the query does not have.
    const slider = screen.getByLabelText('Rating from 0.5 to 5.0 in steps of 0.5') as HTMLInputElement
    // An empty slider (manual surfaces) seeds the range at the liked
    // threshold, so React ignores a change to the value it already rendered.
    // Nudge off the seed first, exactly as moving the thumb would.
    if (slider.dataset.empty === 'true' && slider.value === value) {
      fireEvent.change(slider, { target: { value: value === '0.5' ? '1' : '0.5' } })
    }
    fireEvent.change(slider, { target: { value } })
  }

  it('shows a copy prompt after rating and copies the title + issue string', async () => {
    const user = userEvent.setup()
    const writeText = vi.spyOn(navigator.clipboard, 'writeText').mockResolvedValue(undefined)

    renderRollPage()
    await waitFor(() => expect(screen.getByTestId('save-and-continue')).toBeInTheDocument())

    fireEvent.change(screen.getByLabelText('Rating from 0.5 to 5.0 in steps of 0.5'), {
      target: { value: '2' },
    })

    await user.click(screen.getByTestId('save-and-continue'))

    await waitFor(() => expect(screen.getByTestId('post-rate-copy-prompt')).toBeInTheDocument())
    expect(screen.getByTestId('post-rate-copy-prompt')).toHaveTextContent(
      'You just rated Saga 5 a 2/5.',
    )

    // The post-rate fallback is portaled through the non-modal floating
    // shell, outside the workspace, so it cannot push the stage down.
    const panel = document.body.querySelector('[data-testid="post-rate-floating-panel"]')
    expect(panel).not.toBeNull()
    const workspace = screen.getByTestId('roll-workspace')
    expect(workspace.contains(panel!)).toBe(false)
    const die = screen.getByTestId('main-die-3d')
    expect(workspace.contains(die)).toBe(true)

    const copyButton = screen.getByRole('button', { name: 'Copy Saga 5' })
    await user.click(copyButton)

    expect(writeText).toHaveBeenCalledWith('Saga 5')
    expect(screen.getByText('Copied')).toBeInTheDocument()
  })

  it('keeps the rated comic cover on the dismissable notice after rating', async () => {
    const coverUrl = 'https://images.example.test/saga-4.jpg'
    servedCards = [{
      issue_id: 10,
      thread_id: 1,
      thread_title: 'Saga',
      issue_number: '4',
      cover_image_url: coverUrl,
      has_confirmed_identity: true,
      mapping_state: 'confirmed',
      status: 'read',
    }]

    renderRollPage()
    await waitFor(() => expect(screen.getByTestId('save-and-continue')).toBeInTheDocument())

    pickRating()
    await userEvent.click(screen.getByTestId('save-and-continue'))

    await waitFor(() => expect(screen.getByTestId('post-rate-copy-prompt')).toBeInTheDocument())
    expect(screen.getByTestId('post-rate-cover').querySelector('img')).toHaveAttribute('src', coverUrl)
  })

  it('requests the shared Roll rendition behind the rating, never the original (#8407)', async () => {
    const stored = 'https://comicvine.gamespot.com/a/uploads/scale_small/11/8407/saga-4.jpg'
    servedCards = [{
      issue_id: 10,
      thread_id: 1,
      thread_title: 'Saga',
      issue_number: '4',
      cover_image_url: stored,
      has_confirmed_identity: true,
      mapping_state: 'confirmed',
      status: 'read',
    }]

    renderRollPage()

    await waitFor(() => {
      expect(screen.getByTestId('roll-rate-art').querySelector('.roll-rate-art-image img'))
        .toHaveAttribute('src', stored.replace('scale_small', 'scale_large'))
    })
  })

  it('shows the post-rate undo prompt over a seeded last-read strip (#7544)', async () => {
    const user = userEvent.setup()
    queryClient.setQueryData(queryKeys.roll.lastRead(), cachedLastRead)

    renderRollPage()
    await waitFor(() => expect(screen.getByTestId('save-and-continue')).toBeInTheDocument())

    pickRating()
    await user.click(screen.getByTestId('save-and-continue'))

    // #7544: a fresh rating must surface the undo affordance even when the
    // last-read cache is already populated.
    await waitFor(() => expect(screen.getByTestId('post-rate-copy-prompt')).toBeInTheDocument())
    expect(screen.queryByTestId('last-read-strip')).not.toBeInTheDocument()
  })

  it('keeps die and roll flow reachable while the prompt is visible', async () => {
    const user = userEvent.setup()
    renderRollPage()
    await waitFor(() => expect(screen.getByTestId('save-and-continue')).toBeInTheDocument())

    pickRating()
    await user.click(screen.getByTestId('save-and-continue'))
    await waitFor(() => expect(screen.getByTestId('post-rate-copy-prompt')).toBeInTheDocument())

    expect(screen.getByRole('button', { name: 'Roll the d6' })).toBeInTheDocument()
    expect(screen.queryByTestId('save-and-continue')).not.toBeInTheDocument()
  })

  it('dismissing the prompt removes it without blocking the next roll', async () => {
    const user = userEvent.setup()
    renderRollPage()
    await waitFor(() => expect(screen.getByTestId('save-and-continue')).toBeInTheDocument())

    pickRating()
    await user.click(screen.getByTestId('save-and-continue'))
    await waitFor(() => expect(screen.getByTestId('post-rate-copy-prompt')).toBeInTheDocument())

    await user.click(screen.getByRole('button', { name: 'Dismiss rating saved notice' }))
    expect(screen.queryByTestId('post-rate-copy-prompt')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Roll the d6' })).toBeInTheDocument()
  })

  it('reports the failure/retry state when clipboard access is denied', async () => {
    const user = userEvent.setup()
    vi.spyOn(navigator.clipboard, 'writeText').mockRejectedValue(new Error('clipboard denied'))

    renderRollPage()
    await waitFor(() => expect(screen.getByTestId('save-and-continue')).toBeInTheDocument())

    pickRating()
    await user.click(screen.getByTestId('save-and-continue'))
    await waitFor(() => expect(screen.getByTestId('post-rate-copy-prompt')).toBeInTheDocument())

    await user.click(screen.getByRole('button', { name: 'Copy Saga 5' }))
    expect(screen.getByText('Retry copy')).toBeInTheDocument()
    expect(screen.getByText(/Copy failed/)).toBeInTheDocument()
  })

  it('offers Read Next after rating and opens the destination without marking it read (#8337)', async () => {
    const user = userEvent.setup()
    transport.handlers['GET /api/v2/roll/read-next'] = () => ({
      data: {
        destination: {
          thread_id: 1,
          issue_id: 11,
          thread_title: 'Saga',
          issue_number: '5',
          kind: 'same_series',
        },
      },
    })
    transport.handlers['GET /api/v2/issues/11'] = () => ({
      data: {
        id: 11, thread_id: 1, issue_number: '5', status: 'unread',
        rating: null, position: 5,
      },
    })
    transport.handlers['GET /api/v2/issues/11/affinity'] = () => ({
      data: affinityInsufficientHistory(11),
    })
    transport.handlers['GET /api/v2/issues/11/reader-context'] = () => ({ data: null })
    transport.handlers['GET /api/v2/issues/11/comicvine'] = () => ({ data: null })
    transport.handlers['GET /api/v2/tags/effective/issues/11'] = () => ({
      data: { target_type: 'issue', target_id: 11, direct_tags: [], effective_tags: [] },
    })
    transport.handlers['GET /api/v2/comicvine/issues/11/identity'] = () => ({
      data: {
        issue_id: 11, thread_id: 1, thread_title: 'Saga',
        has_confirmed_identity: false, comicvine_issue_id: null,
        confirmed_mappings: [], candidate_mappings: [],
        has_unresolved: false,
      },
    })

    renderRollPage()
    await waitFor(() => expect(screen.getByTestId('save-and-continue')).toBeInTheDocument())
    pickRating()
    await user.click(screen.getByTestId('save-and-continue'))
    await waitFor(() => expect(screen.getByTestId('post-rate-copy-prompt')).toBeInTheDocument())

    const readNext = await screen.findByRole('button', { name: 'Read next: Saga #5' })
    // The destination was resolved for the exact rated issue.
    const readNextCalls = transport.calls('GET /api/v2/roll/read-next')
    expect(readNextCalls.length).toBeGreaterThan(0)
    expect(readNextCalls[0].query).toMatchObject({ rated_issue_id: ['10'] })

    const ratingWrites = () =>
      transport.ledger.requests().filter(
        (request) => request.method === 'PATCH' && request.path.startsWith('/api/v2/issues/'),
      ).length
    const writesBefore = ratingWrites()
    await user.click(readNext)

    // Popup dismisses and the normal Read Now workspace opens for the
    // destination; opening it writes no rating and spends no roll.
    await waitFor(() =>
      expect(screen.getByTestId('manual-rating-workspace')).toBeInTheDocument(),
    )
    expect(screen.queryByTestId('post-rate-copy-prompt')).not.toBeInTheDocument()
    expect(ratingWrites()).toBe(writesBefore)
    expect(transport.calls('POST /api/v2/roll/offer')).toEqual([])
  })
})
