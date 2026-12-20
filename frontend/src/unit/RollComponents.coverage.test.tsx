import { affinityInsufficientHistory } from './affinityFixtures'
import { fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { MemoryRouter } from 'react-router-dom'
import type { ReactNode } from 'react'
import type { RatingViewData } from '../pages/RollPage/useRatingView'
import { ThreadPool } from '../pages/RollPage/components/ThreadPool'
import { RatingView } from '../pages/RollPage/components/RatingView'
import { RollDiceButton } from '../pages/RollPage/components/RollDiceButton'
import { ToastProvider } from '../contexts/ToastProvider'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'
import type { DiceFaceArt } from '../components/diceTypes'
import type { Thread } from '../types'

let transport: ReadingListTransport

const thread: Thread = {
  id: 1,
  title: 'Saga',
  issues_remaining: 5,
  total_issues: 10,
  next_unread_issue_number: '3',
  queue_position: 1,
  status: 'active',
  is_blocked: false,
  blocking_reasons: [],
  last_activity_at: null,
  last_rating: null,
  notes: null,
  is_test: false,
  created_at: '2000-01-01T00:00:00Z',
}
const callbacks = () => ({
  onThreadClick: vi.fn(), onUnsnooze: vi.fn(), onToggleSnoozed: vi.fn(),
})

function wrap(ui: ReactNode) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return render(
    <QueryClientProvider client={client}>
      <ToastProvider>
        <MemoryRouter>{ui}</MemoryRouter>
      </ToastProvider>
    </QueryClientProvider>,
  )
}

beforeEach(() => {
  const handlers: HandlerMap = {
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
    'GET /api/v2/threads/1/issues': () => ({
      data: {
        issues: [
          { id: 100, thread_id: 1, issue_number: '2', status: 'unread', position: 2, created_at: '2026-01-01T00:00:00Z', read_at: null },
          { id: 101, thread_id: 1, issue_number: '3', status: 'unread', position: 3, created_at: '2026-01-01T00:00:00Z', read_at: null },
        ],
        next_page_token: null, total_count: 2, page_size: 100,
      },
    }),
    'GET /api/v2/threads/1/issueDependencies': () => ({ data: { issues: [] } }),
    'GET /api/v2/threads/1/connections': () => ({ data: { thread_id: 1, connected_threads: [] } }),
    'POST /api/v2/threads/1/issues': () => ({
      data: {
        issues: [{ id: 102, thread_id: 1, issue_number: '2', status: 'unread', position: 2, created_at: '2026-01-01T00:00:00Z', read_at: null }],
        next_page_token: null, total_count: 1, page_size: 100,
      },
    }),
    'POST /api/v2/issue-read-markers': () => ({
      data: { id: 55, operation_type: 'bulk_mark_read', created_at: '2026-01-01T00:00:00Z', undone_at: null, items: [] },
    }),
    'GET /api/v2/tags': () => ({ data: { tags: [] } }),
  }
  for (const issueId of [100, 101, 102]) {
    handlers[`GET /api/v2/issues/${issueId}/affinity`] = () => ({ data: affinityInsufficientHistory(issueId) })
    handlers[`GET /api/v2/issues/${issueId}/reader-context`] = () => ({ data: null })
    handlers[`GET /api/v2/issues/${issueId}/comicvine`] = () => ({
      data: {
        comicvine_issue_id: '', comicvine_url: null, series_name: null, series_id: null,
        issue_number: '2', name: null, description: null, image_url: null, cover_date: null, store_date: null,
        creators: [], story_arcs: [], related_characters: [], related_teams: [], related_creators: [],
      },
    })
    handlers[`GET /api/v2/tags/effective/issues/${issueId}`] = () => ({
      data: { target_type: 'Issue', target_id: issueId, direct_tags: [], effective_tags: [] },
    })
    handlers[`GET /api/v2/comicvine/issues/${issueId}/identity`] = () => ({
      data: {
        issue_id: issueId, thread_id: 1, thread_title: 'Saga', has_confirmed_identity: false,
        comicvine_issue_id: null, confirmed_mappings: [], candidate_mappings: [], has_unresolved: false,
      },
    })
    handlers[`PUT /api/v2/issues/${issueId}/position`] = () => ({ data: {} })
    handlers[`POST /api/v2/issues/${issueId}/read-markers`] = () => ({ data: {} })
    handlers[`POST /api/v2/issues/${issueId}/read-marker-removals`] = () => ({ data: {} })
  }
  handlers['GET /api/v2/tags/effective/threads/1'] = () => ({
    data: { target_type: 'Thread', target_id: 1, direct_tags: [], effective_tags: [] },
  })
  handlers['GET /api/v2/tags/effective/threads/1/issues'] = () => ({
    data: { thread_id: 1, issues: [] },
  })
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

describe('ThreadPool diagnostic removal (#4441)', () => {
  it('renders the empty state and retains available issue controls', async () => {
    const actions = callbacks()
    const { rerender } = wrap(<ThreadPool pool={[]} isRatingView={false} selectedThreadId={null} snoozedThreads={[]} snoozedExpanded={false} unsnoozeIsPending={false} {...actions} />)
    expect(screen.getByText('Nothing to roll yet')).toBeInTheDocument()
    await userEvent.setup().click(screen.getByRole('button', { name: /add a series/i }))
    rerender(
      <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })}>
        <ToastProvider>
          <MemoryRouter><ThreadPool pool={[thread]} isRatingView={false} selectedThreadId={null} snoozedThreads={[]} snoozedExpanded={false} unsnoozeIsPending={false} {...actions} /></MemoryRouter>
        </ToastProvider>
      </QueryClientProvider>,
    )
    expect(screen.queryByText(/waiting for earlier issues/i)).not.toBeInTheDocument()
    expect(screen.queryByText(/out of the roll pool/i)).not.toBeInTheDocument()
    fireEvent.click(screen.getByTestId('roll-candidates-trigger'))
    expect(screen.getByRole('button', { name: /Die face 1: Saga/i })).toBeInTheDocument()
    await userEvent.setup().click(screen.getByRole('button', { name: /Die face 1: Saga/i }))
    expect(actions.onThreadClick).toHaveBeenCalledWith(expect.objectContaining({ id: 1, title: 'Saga' }))
  })

  it('keeps snooze controls visible with the retired skip section gone', async () => {
    const actions = callbacks()
    wrap(<ThreadPool pool={[]} isRatingView={false} selectedThreadId={null} snoozedThreads={[{ id: 3, title: 'Snoozed' }]} snoozedExpanded={true} unsnoozeIsPending={false} {...actions} />)
    expect(screen.getByText('Every series is snoozed')).toBeInTheDocument()
    await userEvent.setup().click(screen.getByRole('button', { name: 'Unsnooze this comic' }))
    expect(actions.onUnsnooze).toHaveBeenCalledWith(3)
    expect(screen.queryByText(/waiting for earlier issues/i)).not.toBeInTheDocument()
  })
})

describe('RatingView', () => {
  function makeData(overrides: Partial<RatingViewData> = {}): RatingViewData {
    return {
      activeRatingThread: { id: 1, title: 'Saga', issues_remaining: 5, total_issues: 10, issue_number: '3', next_issue_number: '4', reading_progress: 'in_progress', queue_position: 0, issue_id: 100, next_issue_id: 101 },
      currentDie: 6, rolledResult: 3, rating: 3.0, predictedDie: 8, errorMessage: '', rateIsPending: false, rerollIsPending: false, onUpdateRating: vi.fn(), onSubmitRating: vi.fn(), onReroll: vi.fn().mockResolvedValue(undefined), onCancel: vi.fn(), onRefreshThread: vi.fn(), readerContext: null, isReaderContextLoading: false, readerContextError: null, ratingViewTopRef: null, issuesRemaining: 5, readingContextRequested: false, readingBoundariesRequested: false, readingOrders: [], connectedThreads: [], onShowContext: vi.fn(), onShowBoundaries: vi.fn(), readingOrdersIsLoading: false, readingOrdersError: null, connectedThreadsIsLoading: false, connectedThreadsError: null, ...overrides,
    }
  }

  it('renders rating states and invokes controls', async () => {
    const onUpdateRating = vi.fn(); const onSubmitRating = vi.fn(); const onReroll = vi.fn().mockResolvedValue(undefined); const onCancel = vi.fn(); const onRefreshThread = vi.fn()
    const user = userEvent.setup()
    wrap(<RatingView data={makeData({ rating: 5, onUpdateRating, onSubmitRating, onReroll, onCancel, onRefreshThread })} />)
    expect(screen.getAllByText(/Saga/).length).toBeGreaterThan(0)
    expect(screen.queryByText('Why this?')).not.toBeInTheDocument()
    expect(screen.getByTestId('reading-context-button')).toBeInTheDocument()
    expect(screen.getByTestId('reading-boundaries-button')).toBeInTheDocument()
    expect(screen.getByTestId('rating-region-reading-optional')).toBeInTheDocument()
    // #3008: the correction action lives in the overflow menu.
    await user.click(screen.getByRole('button', { name: 'Comic corrections' }))
    await user.click(screen.getByRole('menuitem', { name: /fix issue number/i }))
    await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: /cancel/i }))
    const rating = screen.getByRole('slider')
    fireEvent.change(rating, { target: { value: '3' } })
    expect(onUpdateRating).toHaveBeenCalledWith('3')
    await user.click(screen.getByRole('button', { name: /mark read & save/i }))
    await user.click(screen.getByRole('button', { name: /roll again/i }))
    expect(onSubmitRating).toHaveBeenCalled()
    expect(onReroll).toHaveBeenCalled()
  })

  it('renders empty, low-rating, progress, reading-order, and correction states', async () => {
    const callbacks = { onUpdateRating: vi.fn(), onSubmitRating: vi.fn(), onReroll: vi.fn().mockResolvedValue(undefined), onCancel: vi.fn(), onRefreshThread: vi.fn() }
    wrap(<RatingView data={makeData({ activeRatingThread: { id: 1, title: 'Saga', issues_remaining: 1, total_issues: 10, issue_number: '2', next_issue_number: null, reading_progress: 'completed', queue_position: 0, issue_id: 100, next_issue_id: null }, rating: 1, errorMessage: 'Oops', rerollIsPending: true, onUpdateRating: callbacks.onUpdateRating, onSubmitRating: callbacks.onSubmitRating, onReroll: callbacks.onReroll, onCancel: callbacks.onCancel, onRefreshThread: callbacks.onRefreshThread })} />)
    expect(screen.getByText(/This is the last issue/)).toBeInTheDocument()
    expect(screen.getByText('Oops')).toBeInTheDocument()
    expect(screen.queryByText('Why this?')).not.toBeInTheDocument()
    expect(screen.getByTestId('reading-context-button')).toBeInTheDocument()
    expect(screen.getByTestId('reading-boundaries-button')).toBeInTheDocument()
    // #3008: the correction action lives in the overflow menu; confirming a
    // real correction refreshes the thread metadata.
    await userEvent.setup().click(screen.getByRole('button', { name: 'Comic corrections' }))
    await userEvent.setup().click(screen.getByRole('menuitem', { name: /fix issue number/i }))
    await userEvent.setup().click(await screen.findByRole('button', { name: /review changes/i }))
    await userEvent.setup().click(await screen.findByRole('button', { name: /confirm bulk read/i }))
    await waitFor(() => expect(callbacks.onRefreshThread).toHaveBeenCalled())
    fireEvent.change(screen.getByRole('slider'), { target: { value: '2' } })
    await userEvent.setup().click(screen.getByRole('button', { name: 'Rolling…' }))
    await userEvent.setup().click(screen.getByRole('button', { name: 'Cancel roll' }))
  })

  it('renders safe fallbacks for missing thread metadata', async () => {
    wrap(<RatingView data={makeData({ activeRatingThread: { id: 1, title: 'Saga', issues_remaining: 1, total_issues: 10, issue_number: '2', next_issue_number: null, reading_progress: null, queue_position: 0, issue_id: 100, next_issue_id: null }, onUpdateRating: vi.fn(), onSubmitRating: vi.fn(), onReroll: vi.fn().mockResolvedValue(undefined), onCancel: vi.fn(), onRefreshThread: vi.fn() })} />)
    expect(screen.getByText('Saga')).toBeInTheDocument()
    expect(screen.queryByText('Why this?')).not.toBeInTheDocument()
    expect(screen.getByTestId('reading-context-button')).toBeInTheDocument()
    expect(screen.getByTestId('reading-boundaries-button')).toBeInTheDocument()
    expect(screen.getByTestId('rating-region-reading-optional')).toBeInTheDocument()
  })

  it('renders alternate rating, progress, and order boundaries', async () => {
    const callbacks = { onUpdateRating: vi.fn(), onSubmitRating: vi.fn(), onReroll: vi.fn().mockResolvedValue(undefined), onCancel: vi.fn(), onRefreshThread: vi.fn() }
    wrap(<RatingView data={makeData({ activeRatingThread: { id: 1, title: 'Saga', issues_remaining: 2, total_issues: 0, issue_number: null, next_issue_number: null, reading_progress: null, queue_position: 0, issue_id: 100, next_issue_id: null }, rating: 5, predictedDie: 6, rolledResult: 2, onUpdateRating: callbacks.onUpdateRating, onSubmitRating: callbacks.onSubmitRating, onReroll: callbacks.onReroll, onCancel: callbacks.onCancel, onRefreshThread: callbacks.onRefreshThread })} />)
    expect(screen.getByText('Saga')).toBeInTheDocument()
    expect(screen.queryByText('Die stays the same')).not.toBeInTheDocument()
    expect(screen.getByTestId('reading-context-button')).toBeInTheDocument()
    expect(screen.getByTestId('rating-region-reading-optional')).toBeInTheDocument()
    await userEvent.setup().click(screen.getByRole('button', { name: 'Mark read & save' }))
    expect(callbacks.onSubmitRating).toHaveBeenCalledWith(false)
  })

  it('asserts Why this? stays absent while collapsed Reading Context and Reading Boundaries cards are present', async () => {
    wrap(<RatingView data={makeData({ activeRatingThread: { id: 1, title: 'Saga', issues_remaining: 1, total_issues: 10, issue_number: '2', next_issue_number: null, reading_progress: null, queue_position: 0, issue_id: 100, next_issue_id: null }, onUpdateRating: vi.fn(), onSubmitRating: vi.fn(), onReroll: vi.fn().mockResolvedValue(undefined), onCancel: vi.fn(), onRefreshThread: vi.fn() })} />)
    expect(screen.queryByText('Why this?')).not.toBeInTheDocument()
    expect(screen.getByText('Reading Context (optional)')).toBeInTheDocument()
    expect(screen.getByText('Reading Boundaries (optional)')).toBeInTheDocument()
    expect(screen.getByTestId('reading-context-button')).toBeInTheDocument()
    expect(screen.getByTestId('reading-boundaries-button')).toBeInTheDocument()
    expect(screen.getByTestId('rating-region-reading-optional')).toBeInTheDocument()
    expect(screen.queryByTestId('rating-region-reading-context')).not.toBeInTheDocument()
    expect(screen.queryByTestId('rating-region-reading-boundaries')).not.toBeInTheDocument()
    expect(screen.getByTestId('rating-pillars-grid').className).not.toContain('xl:grid-cols-[repeat(auto-fit')
    expect(screen.getByTestId('rating-region-comic')).toBeInTheDocument()
    expect(screen.getByTestId('rating-region-decision')).toBeInTheDocument()
  })
})

// The preview/focus caption tests drive the idle die showcase through the
// real RollDiceButton value/caption contract (the caption suite's own
// already-converted file covers the same surface at value-selected faces).
describe('Roll die caption preview and focus (#6792)', () => {
  it('updates the caption when the idle die previews an action, with no truncated action title', () => {
    const faceArt: DiceFaceArt[] = [
      { face: 1, issueId: 11, threadId: 7, coverUrl: null, identityLabel: 'Saga #7' },
      { face: 3, issueId: null, coverUrl: null, action: { kind: 'roll-again' } },
    ]
    wrap(
      <RollDiceButton
        sides={20}
        value={3}
        isRolling={false}
        hasRolled
        faceArt={faceArt}
        onRoll={vi.fn()}
      />,
    )

    const caption = screen.getByTestId('roll-dice-caption')
    expect(caption).toHaveAttribute('data-face-kind', 'action')
    expect(caption).toHaveTextContent('Face 3 of 20')
    expect(caption).toHaveTextContent('Roll Again')
    // Scope to the caption: when WebGL is unavailable the 3D fallback surface
    // renders the same special-face label text elsewhere in the button.
    const captionTitle = within(caption).getByText('Roll Again')
    expect(captionTitle).toHaveClass('roll-dice-caption-title-text')
    expect(captionTitle.closest('.roll-dice-caption-title'))
      .toHaveAttribute('data-face-kind', 'action')
    // The action title is never ellipsized; only optional target detail may truncate.
    expect(document.querySelector('.roll-dice-caption-action-target')).toBeNull()
    expect(screen.getByTestId('main-die-3d')).toHaveAccessibleName(
      'Roll the dice. Roll Again: roll this die again',
    )
  })

  it('pauses the idle showcase and names the action face when the Roll button is keyboard-focused', async () => {
    const user = userEvent.setup()
    const faceArt: DiceFaceArt[] = [
      { face: 1, issueId: 11, threadId: 7, coverUrl: null, identityLabel: 'Saga #7' },
      {
        face: 2,
        issueId: null,
        threadId: null,
        coverUrl: null,
        action: {
          kind: 'finish-him',
          target: { issueId: 11, identityLabel: 'Saga #7', reason: 'closest to finishing' },
        },
      },
    ]
    const onRoll = vi.fn()
    wrap(
      <RollDiceButton
        sides={6}
        value={2}
        isRolling={false}
        hasRolled
        faceArt={faceArt}
        onRoll={onRoll}
      />,
    )

    await user.tab()
    const button = screen.getByTestId('main-die-3d')
    expect(button).toHaveFocus()

    const caption = screen.getByTestId('roll-dice-caption')
    expect(caption).toHaveAttribute('data-face-kind', 'action')
    expect(caption).toHaveAttribute('data-action-kind', 'finish-him')
    expect(caption).toHaveTextContent('Face 2 of 6')
    expect(caption).toHaveTextContent('Finish Him!')
    expect(caption).toHaveTextContent('Saga #7')
    // Scope to the caption for the same fallback-label reason as above: a
    // global text query races the WebGL-fallback surface rendering.
    expect(within(caption).getByText('Finish Him!'))
      .toHaveClass('roll-dice-caption-title-text')
    expect(button).toHaveAccessibleName(
      'Roll the dice. Finish Him!: Saga #7, closest to finishing',
    )

    await user.keyboard('{Enter}')
    expect(onRoll).toHaveBeenCalledTimes(1)
  })
})
