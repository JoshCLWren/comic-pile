/**
 * #7519: Roll again must switch the result screen to the new offer without
 * leaving any of the previous offer's data or actions live.
 *
 * The flow is the real RollPage over the real services: roll A, Roll Again
 * while the offer is held, then B arrives. While the offer is pending the old
 * result must be hidden and inert, and right after B arrives every read and
 * action must target B's exact issue id — never A's.
 */
import { act, fireEvent, render, renderHook, screen, waitFor, within } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import RollPage from '../pages/RollPage'
import { ToastProvider } from '../contexts/ToastProvider'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { affinityInsufficientHistory } from './affinityFixtures'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'
import { ROLL_SETTLE_TIMEOUT_MS } from '../pages/RollPage/useRollActions'
import { useRollRating } from '../pages/RollPage/useRollRating'
import { useRollPageState } from '../pages/RollPage/useRollPageState'
import {
  readRollPendingSelection,
  useRollPendingSelectionController,
  writeRollPendingSelection,
} from '../state/rollPendingSelection'

const SETTLE_TIMEOUT = ROLL_SETTLE_TIMEOUT_MS + 1_000 + 2_000
const LADDER = [2, 4, 6, 8, 10, 12, 20]

const THREADS = [
  { id: 1, title: 'Daredevil', issueId: 100, comicVineId: '21508', issueNumber: '174' },
  { id: 2, title: 'Void Rivals', issueId: 200, comicVineId: '99003', issueNumber: '3' },
  { id: 3, title: 'Saga', issueId: 300, comicVineId: '99004', issueNumber: '1' },
  { id: 4, title: 'X-Men', issueId: 400, comicVineId: '99005', issueNumber: '1' },
  { id: 5, title: 'Animal Man', issueId: 500, comicVineId: '99006', issueNumber: '1' },
  { id: 6, title: 'Y: The Last Man', issueId: 600, comicVineId: '99007', issueNumber: '1' },
]

function threadById(id: number) {
  const thread = THREADS.find((candidate) => candidate.id === id)
  if (!thread) throw new Error(`unknown thread ${id}`)
  return thread
}

function offerFor(id: number, die: number) {
  const thread = threadById(id)
  return {
    thread_id: thread.id,
    result: thread.id,
    title: thread.title,
    format: 'issue',
    issues_remaining: 2,
    queue_position: thread.id,
    die_size: die,
    offset: 0,
    snoozed_count: thread.id === 2 ? 1 : 0,
    issue_id: thread.issueId,
    issue_number: thread.issueNumber,
    next_issue_id: null,
    next_issue_number: null,
    total_issues: 3,
    reading_progress: null,
    explanation: `${thread.title} #${thread.issueNumber} is next in your queue.`,
  }
}

function facePlan(die: number, ids: number[]) {
  return {
    die,
    comic_count: ids.length,
    requires_roll: ids.length >= 2,
    resolving_faces: ids.map((_, index) => index + 1),
    faces: ids.map((id, index) => ({
      number: index + 1,
      kind: 'comic' as const,
      thread_id: id,
      issue_id: threadById(id).issueId,
    })),
  }
}

let transport: ReadingListTransport
let releaseIdentityB: (() => void) | null
let identityBGate: Promise<void>
let offerBRelease: (() => void) | null
let offerBGate: Promise<void>
let offers: number
let die: number
let rateWrites: string[]

function identityFor(threadId: number) {
  const thread = threadById(threadId)
  return {
    issue_id: thread.issueId,
    thread_id: thread.id,
    thread_title: thread.title,
    has_confirmed_identity: true,
    comicvine_issue_id: thread.comicVineId,
    confirmed_mappings: [],
    candidate_mappings: [],
    has_unresolved: false,
  }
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
  localStorage.clear()
  sessionStorage.clear()
  offers = 0
  die = 6
  rateWrites = []
  identityBGate = new Promise<void>((resolve) => { releaseIdentityB = resolve })
  offerBGate = new Promise<void>((resolve) => { offerBRelease = resolve })

  const handlers: HandlerMap = {
    'GET /api/v2/roll/die-state': () => ({
      data: { die, ladder: LADDER, default_die: 6, last_roll: null },
    }),
    'GET /api/v2/roll/eligible-issue-ids': () => ({
      data: {
        die,
        thread_ids: THREADS.map((thread) => thread.id),
        issue_ids: THREADS.map((thread) => thread.issueId),
        pool_reason: 'ready',
        graph_status: 'ok',
        face_plan: facePlan(die, THREADS.map((thread) => thread.id)),
      },
    }),
    'POST /api/v2/issues/cards': () => ({
      data: {
        items: THREADS.map((thread) => ({
          issue_id: thread.issueId,
          thread_id: thread.id,
          thread_title: thread.title,
          issue_number: thread.issueNumber,
          status: 'unread',
          mapping_state: 'mapped',
          has_confirmed_identity: true,
          cover_image_url: null,
        })),
      },
    }),
    'POST /api/v2/roll/offer': async () => {
      offers += 1
      if (offers === 1) return { data: offerFor(1, die) }
      await offerBGate
      die = 8
      return { data: offerFor(2, die) }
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
        threads: THREADS.map((thread) => ({ id: thread.id, title: thread.title, status: 'active' })),
        next_page_token: null,
        total_count: THREADS.length,
        active_count: THREADS.length,
        filtered_count: THREADS.length,
      },
    }),
    'POST /api/v2/threads:batchGet': () => ({
      data: {
        threads: THREADS.map((thread) => ({
          id: thread.id,
          title: thread.title,
          series_cover_image_url: null,
        })),
      },
    }),
    'GET /api/v2/reading-mode': () => ({
      data: { bandwidth: null, intent: null, source: null, suggested: false },
    }),
    'GET /api/v2/tags': () => ({ data: { tags: [] } }),
  }

  for (const thread of THREADS) {
    const issueId = thread.issueId
    handlers[`GET /api/v2/issues/${issueId}/affinity`] = () => ({
      data: affinityInsufficientHistory(issueId),
    })
    handlers[`GET /api/v2/issues/${issueId}/reader-context`] = () => ({ data: null })
    handlers[`GET /api/v2/issues/${issueId}/comicvine`] = () => ({ data: null })
    handlers[`GET /api/v2/tags/effective/issues/${issueId}`] = () => ({
      data: { target_type: 'issue', target_id: issueId, direct_tags: [], effective_tags: [] },
    })
    handlers[`GET /api/v2/comicvine/issues/${issueId}/identity`] = async () => {
      if (thread.id === 2) await identityBGate
      return { data: identityFor(thread.id) }
    }
    handlers[`PATCH /api/v2/issues/${issueId}`] = () => {
      rateWrites.push(`PATCH /api/v2/issues/${issueId}`)
      return {
        data: {
          thread: {
            thread_id: thread.id,
            issues_remaining: 1,
            status: 'active',
            last_rating: 4,
            reading_progress: '50.0%',
            next_unread_issue_id: null,
          },
          issue: {
            issue_id: issueId,
            issue_number: thread.issueNumber,
            thread_title: thread.title,
            read_at: '2026-12-20T00:00:00Z',
          },
          read_event_created: false,
          die_after: die,
        },
      }
    }
  }

  handlers['GET /api/v2/roll/read-next'] = () => ({ data: { destination: null } })
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  expect(unhandled).toEqual([])
})

describe('Roll Again result screen issue binding (#7519)', () => {
  it('hides the old result while pending and binds the new result and save to B', async () => {
    renderRollPage()
    await waitFor(() =>
      expect(screen.getByTestId('roll-candidates-trigger')).toHaveTextContent('Comics in this roll (6)'),
    )

    // Roll A: Daredevil #174, ComicVine #21508.
    fireEvent.click(screen.getByRole('button', { name: 'Roll the d6' }))
    await waitFor(
      () => expect(screen.getByTestId('comic-header-title')).toHaveTextContent('Daredevil'),
      { timeout: SETTLE_TIMEOUT },
    )
    fireEvent.click(screen.getByRole('button', { name: 'Manage' }))
    const providerA = await screen.findByRole('menuitem', { name: 'View on ComicVine' })
    expect(providerA).toBeVisible()
    expect(providerA).toHaveAttribute('href', expect.stringContaining('4000-21508'))
    expect(providerA).not.toHaveTextContent(/21508/)
    fireEvent.keyDown(screen.getByRole('menu'), { key: 'Escape' })
    expect(offers).toBe(1)

    // Pick a rating on A so Save would be live if the old result stayed usable.
    // Read it replaces the offer in place, so the view returns to its start (#2286).
    const ratingTop = screen.getByTestId('rating-view-top')
    const scrollToStart = vi.fn()
    ratingTop.scrollIntoView = scrollToStart
    fireEvent.click(screen.getByRole('button', { name: 'Read it' }))
    expect(scrollToStart).toHaveBeenCalledWith({ block: 'start' })
    expect(ratingTop).toHaveFocus()
    fireEvent.change(screen.getByRole('slider'), { target: { value: '4.0' } })
    await waitFor(() => expect(screen.getByTestId('save-and-continue')).toBeEnabled())

    // Roll Again: keep the offer pending while checking the old result's controls.
    fireEvent.click(screen.getByTestId('reroll-offer'))
    await waitFor(() => expect(offers).toBe(2))

    const rateStage = screen.getByTestId('roll-rate-stage')
    expect(rateStage).toHaveAttribute('hidden')
    expect(rateStage).toHaveAttribute('inert')
    expect(within(rateStage).queryAllByRole('button')).toHaveLength(0)
    expect(screen.getByTestId('roll-winner-announcement')).toHaveTextContent('Rolling…')
    const save = screen.getByTestId('save-and-continue')
    expect(save).toBeInTheDocument()
    expect(screen.getByTestId('comic-header-title')).toHaveTextContent('Daredevil')
    // No rating write can fire while the pending offer is unanswered.
    expect(rateWrites).toEqual([])

    // B arrives: Void Rivals #3, ComicVine #99003. B's identity read is still
    // held, so any frame that rendered A's ComicVine id under B's title would
    // be visible as #21508 in the result screen right now.
    await act(async () => {
      offerBRelease?.()
      await Promise.resolve()
    })
    await waitFor(
      () => expect(screen.getByTestId('comic-header-title')).toHaveTextContent('Void Rivals'),
      { timeout: SETTLE_TIMEOUT },
    )
    await waitFor(() => expect(rateStage).not.toHaveAttribute('hidden'))
    expect(rateStage).not.toHaveAttribute('inert')

    const resultScreen = screen.getByTestId('rating-view-top')
    expect(resultScreen).toHaveTextContent('Void Rivals')
    expect(resultScreen).not.toHaveTextContent('COMICVINE #21508')
    expect(resultScreen).not.toHaveTextContent('Daredevil')

    fireEvent.click(screen.getByRole('button', { name: 'Manage' }))
    expect(screen.queryByRole('menuitem', { name: 'View on ComicVine' })).not.toBeInTheDocument()
    fireEvent.keyDown(screen.getByRole('menu'), { key: 'Escape' })

    // Once B's identity lands it replaces the loading state with B's id.
    await act(async () => {
      releaseIdentityB?.()
      await Promise.resolve()
    })
    fireEvent.click(screen.getByRole('button', { name: 'Manage' }))
    const providerB = await screen.findByRole('menuitem', { name: 'View on ComicVine' })
    expect(providerB).toBeVisible()
    expect(providerB).toHaveAttribute('href', expect.stringContaining('4000-99003'))
    expect(providerB).not.toHaveTextContent(/99003/)
    fireEvent.keyDown(screen.getByRole('menu'), { key: 'Escape' })

    // The new result starts a fresh rating session at the prediction floor
    // (#7751): Save is already usable, but nothing has been written yet.
    fireEvent.click(screen.getByRole('button', { name: 'Read it' }))
    expect(screen.getByTestId('save-and-continue')).toBeEnabled()
    expect(rateWrites).toEqual([])
    fireEvent.change(screen.getByRole('slider'), { target: { value: '4.0' } })
    await waitFor(() => expect(screen.getByTestId('save-and-continue')).toBeEnabled())
    fireEvent.click(screen.getByTestId('save-and-continue'))
    await waitFor(() => expect(rateWrites).toEqual(['PATCH /api/v2/issues/200']))
    expect(rateWrites).not.toContain('PATCH /api/v2/issues/100')
  })
})

describe('Result-screen action binding (#7519)', () => {
  it('cancel only clears the exact offer it was rendered from, keeping a newer pending offer', async () => {
    const { result } = renderHook(() => {
      const state = useRollPageState()
      const pendingSelection = useRollPendingSelectionController(1)
      const rating = useRollRating({
        state,
        rateMutation: { mutate: vi.fn(), isPending: false },
        refetchRollPool: vi.fn().mockResolvedValue(undefined),
        pendingSelection,
      })
      return { state, pendingSelection, rating }
    })
    act(() => {
      result.current.state.setActiveRatingThread({
        id: 1,
        title: 'Daredevil',
        issues_remaining: 2,
        queue_position: 1,
        total_issues: 3,
        reading_progress: null,
        issue_id: 100,
        issue_number: '174',
        next_issue_id: null,
        next_issue_number: null,
        last_rolled_result: 1,
      })
      result.current.state.setIsRatingView(true)
      writeRollPendingSelection(1, { threadId: 2, issueId: 200, title: 'Void Rivals' })
    })

    await act(async () => {
      await result.current.rating.handleCancelRating({ threadId: 1, issueId: 100 })
    })
    expect(readRollPendingSelection(1)).toMatchObject({ threadId: 2, issueId: 200 })

    await act(async () => {
      await result.current.rating.handleCancelRating({ threadId: 2, issueId: 200 })
    })
    expect(readRollPendingSelection(1)).toBeNull()
  })
})
