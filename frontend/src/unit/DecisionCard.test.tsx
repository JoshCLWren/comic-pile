import { fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { DecisionCard } from '../pages/RollPage/components/DecisionCard'
import { threadsApi } from '../services/api-threads'
import type { IssueAffinityResponse } from '../services/api-issues'
import { affinityInsufficientHistory } from './affinityFixtures'
import { cast } from '../utils/cast'

function makeDecisionCardProps(overrides: Partial<DecisionCardProps> = {}) {
  return {
    activeRatingThread: {
      id: 1,
      title: 'Test Comic',
      issues_remaining: 3,
      queue_position: 1,
      total_issues: null,
      reading_progress: null,
      issue_id: null,
      issue_number: null,
      next_issue_id: null,
      next_issue_number: null,
      last_rolled_result: null,
    },
    currentDie: 6,
    rating: 3.0,
    predictedDie: 8,
    errorMessage: '',
    rateIsPending: false,
    rerollIsPending: false,
    onUpdateRating: vi.fn(),
    onSubmitRating: vi.fn(),
    onReroll: vi.fn().mockResolvedValue(undefined),
    onCancel: vi.fn(),
    // The Roll decision always wires the manual picker (RollPage/RatingView);
    // tests opt out explicitly when they exercise the embedded manual variant.
    onOpenOverride: vi.fn(),
    ...overrides,
  }
}

interface DecisionCardProps {
  activeRatingThread: any
  manual?: boolean
  currentDie: number
  rating: number | null
  predictedDie: number
  prediction?: IssueAffinityResponse
  predictionIsPending?: boolean
  predictionIsError?: boolean
  errorMessage: string
  rateIsPending: boolean
  rerollIsPending?: boolean
  onUpdateRating: (value: string) => void
  onSubmitRating: (finishSession: boolean) => void
  onReroll?: () => Promise<void>
  onResetDice?: () => void
  onCancel: () => void
  onOpenOverride?: () => void
}

function renderDecisionCard(props: DecisionCardProps): void {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <DecisionCard {...props} />
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

function ratingReadout(): HTMLElement {
  return screen.getByTestId('decision-card')
}

afterEach(() => {
  vi.restoreAllMocks()
})

describe('DecisionCard', () => {
  it('offers an explicit reset after the eligible library is exhausted', async () => {
    const onResetDice = vi.fn()
    renderDecisionCard(makeDecisionCardProps({
      errorMessage: 'No other comics can be rolled right now. Reset Dice to clear temporary snoozes, or wait until tomorrow.',
      onResetDice,
    }))
    expect(onResetDice).not.toHaveBeenCalled()
    await userEvent.setup().click(screen.getByRole('button', { name: 'Reset Dice' }))
    expect(onResetDice).toHaveBeenCalledTimes(1)
  })

  it('invokes the Rust reroll action from the rating view', async () => {
    const onReroll = vi.fn().mockResolvedValue(undefined)
    renderDecisionCard(makeDecisionCardProps({ onReroll }))

    await userEvent.setup().click(screen.getByTestId('reroll-offer'))

    expect(onReroll).toHaveBeenCalledTimes(1)
  })

  it('renders rating states and invokes controls in automatic mode', async () => {
    const callbacks = makeDecisionCardProps()
    const user = userEvent.setup()

    renderDecisionCard(callbacks)

    expect(screen.getByText('Your rating')).toBeInTheDocument()
    expect(screen.getByText('3.0')).toBeInTheDocument()

    // Automatic mode keeps the ladder move readout and its glossary link.
    expect(ratingReadout().textContent).toContain('d6 → d8')

    const ratingSlider = screen.getByRole('slider')
    expect(ratingSlider).toHaveValue('3')

    await user.click(screen.getByRole('button', { name: /mark read & save/i }))
    expect(callbacks.onSubmitRating).toHaveBeenCalledWith(false)

    await user.click(screen.getByRole('button', { name: /roll again/i }))
    expect(callbacks.onReroll).toHaveBeenCalled()

    await user.click(screen.getByRole('button', { name: /cancel roll/i }))
    expect(callbacks.onCancel).toHaveBeenCalled()
  })

  it('keeps the ladder move when no die is pinned', () => {
    const callbacks = makeDecisionCardProps({
      currentDie: 6,
      predictedDie: 8,
    })

    renderDecisionCard(callbacks)

    expect(ratingReadout().textContent).toContain('d6 → d8')
  })

  it('forwards rating changes', () => {
    const callbacks = makeDecisionCardProps()

    renderDecisionCard(callbacks)

    fireEvent.change(screen.getByRole('slider'), { target: { value: '4.0' } })
    expect(callbacks.onUpdateRating).toHaveBeenCalledWith('4.0')
  })

  it('folds the prediction into the rating card instead of a separate panel', () => {
    const prediction = cast<IssueAffinityResponse>({
      ...affinityInsufficientHistory(100),
      status: 'ready',
      estimate: 4.25,
      model: 'personal_mean',
      history_rows: 4,
      personal_mean: 4.25,
    })
    renderDecisionCard(makeDecisionCardProps({
      activeRatingThread: { ...makeDecisionCardProps().activeRatingThread, issue_id: 100 },
      prediction,
      predictionIsPending: false,
      predictionIsError: false,
    }))

    const card = screen.getByTestId('decision-card')
    const panel = within(card).getByTestId('issue-affinity-panel')
    expect(panel).toHaveTextContent('4.5 / 5')
    expect(panel).toHaveTextContent('Based on your rating average · 4 rated comics')
  })

  it('keeps the prediction out of the embedded manual rating', () => {
    renderDecisionCard(makeDecisionCardProps({
      manual: true,
      activeRatingThread: { ...makeDecisionCardProps().activeRatingThread, issue_id: 100 },
      prediction: cast<IssueAffinityResponse>({
        ...affinityInsufficientHistory(100),
        status: 'ready',
        estimate: 4.25,
      }),
      predictionIsPending: false,
      predictionIsError: false,
    }))

    expect(screen.queryByTestId('issue-affinity-panel')).not.toBeInTheDocument()
  })

  it('starts unpicked with Save disabled and never submits a default', () => {
    const callbacks = makeDecisionCardProps({ rating: null, predictedDie: 6 })

    renderDecisionCard(callbacks)

    expect(screen.getByText('–')).toBeInTheDocument()
    expect(screen.getByText('Pick a rating first.')).toBeInTheDocument()
    expect(screen.getByTestId('rating-empty-prompt')).toHaveTextContent('Tap to rate')

    const save = screen.getByRole('button', { name: /mark read & save/i })
    expect(save).toBeDisabled()
    expect(save).toHaveAttribute('aria-describedby', 'queue-effect')
    fireEvent.click(save)
    expect(callbacks.onSubmitRating).not.toHaveBeenCalled()

    const slider = screen.getByRole('slider')
    // The keyboard seed is the liked line, but nothing reads as picked.
    expect(slider).toHaveValue('4')
    expect(slider).toHaveAttribute('aria-valuetext', 'No rating yet')
  })

  it('uses an empty primary pointer down to commit a resting-thumb click', () => {
    const onUpdateRating = vi.fn()
    renderDecisionCard(makeDecisionCardProps({ rating: null, onUpdateRating }))
    const slider = screen.getByRole('slider')
    expect(slider).toHaveValue('4')
    fireEvent.pointerDown(slider, { button: 2, pointerId: 2 })
    fireEvent.click(slider, { detail: 1 })
    expect(onUpdateRating).not.toHaveBeenCalled()
    fireEvent.pointerDown(slider, { button: 0, pointerId: 1 })
    fireEvent.pointerCancel(slider, { pointerId: 1 })
    fireEvent.click(slider, { detail: 1 })
    expect(onUpdateRating).not.toHaveBeenCalled()
    fireEvent.pointerDown(slider, { button: 0, pointerId: 1 })
    expect(onUpdateRating).not.toHaveBeenCalled()
    fireEvent.click(slider, { detail: 1 })
    expect(onUpdateRating).toHaveBeenCalledExactlyOnceWith('4')
  })

  it('shows error message when present', () => {
    const callbacks = makeDecisionCardProps({
      errorMessage: 'Failed to save rating',
    })

    renderDecisionCard(callbacks)

    expect(screen.getByText('Failed to save rating')).toBeInTheDocument()
  })

  it('shows loading states for async operations', () => {
    const callbacks = makeDecisionCardProps({
      rateIsPending: true,
      rerollIsPending: true,
    })

    renderDecisionCard(callbacks)

    expect(screen.getByRole('button', { name: /saving…/i })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: /rolling…/i })).toBeInTheDocument()
  })

  it('never renders a skip control: reroll is the only move-past action', () => {
    const callbacks = makeDecisionCardProps()

    renderDecisionCard(callbacks)

    expect(screen.queryByTestId('skip-roll')).not.toBeInTheDocument()
    expect(screen.queryByTestId('skip-confirm-dialog')).not.toBeInTheDocument()
    expect(screen.getByTestId('reroll-offer')).toBeInTheDocument()
  })
})
describe('Manage menu on the Roll decision (#7543)', () => {
  it('groups the rare result actions and keeps their labels explicit', async () => {
    const user = userEvent.setup()
    renderDecisionCard(makeDecisionCardProps())

    // The old bare "Stop reading" button no longer competes with the primary row.
    expect(screen.queryByRole('button', { name: 'Stop reading Test Comic' })).not.toBeInTheDocument()
    expect(
      within(screen.getByTestId('rating-secondary-actions')).getByRole('button', { name: 'Manage' }),
    ).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Manage' }))
    const menu = screen.getByRole('menu', { name: 'Manage' })
    expect(menu).toHaveTextContent('Stop reading this series')
    expect(menu).toHaveTextContent('Drops its unread issues from your reading order. Reading history and ratings stay.')
    expect(menu).toHaveTextContent('Pick manually')
    expect(menu).toHaveTextContent('Choose a specific series to read directly.')
  })

  it('opens the one shared Stop reading confirmation for the active series', async () => {
    const user = userEvent.setup()
    renderDecisionCard(makeDecisionCardProps())

    await user.click(screen.getByRole('button', { name: 'Manage' }))
    await user.click(screen.getByRole('menuitem', { name: 'Stop reading this series' }))

    const dialog = screen.getByRole('dialog', { name: 'Stop reading this series' })
    expect(within(dialog).getByText('Test Comic')).toBeInTheDocument()
  })

  it('keeps the exact stop mutation behind the renamed menu item', async () => {
    const stopReadingSeries = vi.spyOn(threadsApi, 'stopReadingSeries').mockResolvedValue({
      thread_id: 1,
      scope: 'auto',
      collection_exclusion_id: 11,
      already_stopped: false,
      affected_thread_ids: [1],
      excluded_thread_ids: [1],
      abandoned_issue_ids: [],
      affected_list_ids: [],
      newly_skipped_entry_count: 0,
      bypassed_prerequisite_ids: [],
    })
    const user = userEvent.setup()
    renderDecisionCard(makeDecisionCardProps())

    await user.click(screen.getByRole('button', { name: 'Manage' }))
    await user.click(screen.getByRole('menuitem', { name: 'Stop reading this series' }))
    await user.click(await screen.findByRole('button', { name: 'Stop reading “Test Comic”' }))

    await waitFor(() => expect(stopReadingSeries).toHaveBeenCalledWith({ thread_id: 1 }))
  })

  it('routes Pick manually through the existing picker callback', async () => {
    const user = userEvent.setup()
    const onOpenOverride = vi.fn()
    renderDecisionCard(makeDecisionCardProps({ onOpenOverride }))

    await user.click(screen.getByRole('button', { name: 'Manage' }))
    await user.click(screen.getByRole('menuitem', { name: 'Pick manually' }))

    expect(onOpenOverride).toHaveBeenCalledTimes(1)
  })
})
