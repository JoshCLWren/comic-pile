import { render, screen } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ToastProvider } from '../contexts/ToastProvider'
import api from '../services/api'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'
import { RatingView } from '../pages/RollPage/components/RatingView'
import { computePredictedDie } from '../pages/RollPage/utils'
import { cast } from '../utils/cast'
import type { RatingViewData } from '../pages/RollPage/useRatingView'


const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger

beforeEach(() => {
  ledger = installNetworkLedger(api)
})

afterEach(() => {
  // The initial preview renders from the data it is given and sends nothing.
  expect(ledger.requests()).toEqual([])
  api.defaults.adapter = originalAdapter
})

const callbacks = {
  onUpdateRating: vi.fn(),
  onSubmitRating: vi.fn(),
  onSnooze: vi.fn(),
  onCancel: vi.fn(),
  onRefreshThread: vi.fn(),
}

function renderRatingView({ currentDie, rating, predictedDie }: { currentDie: number; rating: number; predictedDie: number }) {
  return render(
    <MemoryRouter>
      <ToastProvider>
        <RatingView data={{
          activeRatingThread: {
            id: 1,
            title: 'Test',
            issues_remaining: 3,
            total_issues: 10,
            reading_progress: 'in_progress',
            issue_id: null,
            issue_number: '1',
            next_issue_id: null,
            next_issue_number: null,
            last_rolled_result: null,
            queue_position: 0,
          },
          currentDie,
          rolledResult: null,
          rating,
          predictedDie,
          errorMessage: '',
          rateIsPending: false,
          snoozeIsPending: false,
          onUpdateRating: callbacks.onUpdateRating,
          onSubmitRating: callbacks.onSubmitRating,
          onSnooze: callbacks.onSnooze,
          onCancel: callbacks.onCancel,
          onRefreshThread: callbacks.onRefreshThread,
          readerContext: null,
          isReaderContextLoading: false,
          readerContextError: null,
          ratingViewTopRef: null,
          issuesRemaining: 3,
          readingContextRequested: false,
          readingBoundariesRequested: false,
          readingOrders: [],
          connectedThreads: [],
          onShowContext: vi.fn(),
          onShowBoundaries: vi.fn(),
          readingOrdersIsLoading: false,
          readingOrdersError: null,
          connectedThreadsIsLoading: false,
          connectedThreadsError: null,
        }} />
      </ToastProvider>
    </MemoryRouter>
  )
}

describe('RatingView initial preview', () => {
  it('shows correct die transition and direction for low rating', () => {
    renderRatingView({ currentDie: 20, rating: 3.0, predictedDie: 20 })
    expect(screen.getByText('d20 → d20')).toBeInTheDocument()
    expect(screen.queryByText('More variety next roll')).not.toBeInTheDocument()
  })

  it('shows the d8 → d10 projection for a d8 current die at default rating 3.0', () => {
    renderRatingView({ currentDie: 8, rating: 3.0, predictedDie: computePredictedDie(8, 3.0) })
    expect(screen.getByText('d8 → d10')).toBeInTheDocument()
    expect(screen.queryByText('d8 → d8')).not.toBeInTheDocument()
    expect(screen.queryByText('Die stays the same')).not.toBeInTheDocument()
    expect(screen.queryByText('More variety next roll')).not.toBeInTheDocument()
  })

  it('renders the d6 → d8 projection for a second die rung at default rating 3.0', () => {
    renderRatingView({ currentDie: 6, rating: 3.0, predictedDie: computePredictedDie(6, 3.0) })
    expect(screen.getByText('d6 → d8')).toBeInTheDocument()
    expect(screen.queryByText('d6 → d6')).not.toBeInTheDocument()
    expect(screen.queryByText('More variety next roll')).not.toBeInTheDocument()
  })

  it('computePredictedDie steps up for resume path at default rating 3.0 with d20', () => {
    expect(computePredictedDie(20, 3.0)).toBe(20)
  })

  it('computePredictedDie steps down for high rating', () => {
    expect(computePredictedDie(20, 4.0)).toBe(12)
    expect(computePredictedDie(20, 5.0)).toBe(12)
  })

  it('computePredictedDie keeps the current die when no rating is picked', () => {
    expect(computePredictedDie(20, null)).toBe(20)
    expect(computePredictedDie(6, null)).toBe(6)
  })

  it('computePredictedDie handles boundaries', () => {
    expect(computePredictedDie(4, 3.0)).toBe(6)
    expect(computePredictedDie(2, 4.0)).toBe(2)
    expect(computePredictedDie(2, 3.0)).toBe(4)
    expect(computePredictedDie(20, 3.0)).toBe(20)
  })

  it('computePredictedDie falls back to 6 when currentDie is falsy', () => {
    expect(computePredictedDie(0, 3.0)).toBe(8)
    expect(computePredictedDie(cast<number>(undefined), 4.0)).toBe(4)
  })
})
