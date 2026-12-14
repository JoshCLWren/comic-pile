import { render, screen } from '@testing-library/react'
import type { ReactNode } from 'react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import '@testing-library/jest-dom'
import RollPage from '../pages/RollPage'
import { useStaleThreads } from '../hooks/useThread'
import {
 useDismissPending,
 useRoll,
 useSetDie,
} from '../hooks/useRoll'
import { useSnooze } from '../hooks/useSnooze'
import { useMoveToBack, useMoveToFront, useShuffleQueue } from '../hooks/useQueue'
import { useRate } from '../hooks'
import { useRollDieState, useRollEligibleIssueIds, useRollIssueCards } from '../hooks/useRollResources'
import { writeRollSnoozes } from '../services/api-roll'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import { ToastProvider } from '../contexts/ToastProvider'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'

const navigateSpy = vi.fn()

vi.mock('react-router-dom', async () => {
  const actual = await vi.importActual('react-router-dom')
  return {
    ...actual,
    useNavigate: () => navigateSpy,
  }
})

vi.mock('../components/LazyDice3D', () => ({
  default: ({ sides, value }: { sides: number; value: number }) => (
    <div data-testid="lazy-dice" data-sides={String(sides)} data-value={String(value)} />
  ),
}))

vi.mock('../components/GlossaryLink', () => ({
  default: ({ children }: { children: ReactNode }) => <>{children}</>,
}))

vi.mock('../hooks/useThread', () => ({ useStaleThreads: vi.fn() }))
vi.mock('../hooks/useRollResources', () => ({
  useRollDieState: vi.fn(),
  useRollEligibleIssueIds: vi.fn(),
  useRollIssueCards: vi.fn(),
}))
vi.mock('../hooks/useRoll', () => ({
  useUnsnooze: () => ({ mutate: vi.fn().mockResolvedValue({}), isPending: false }),
  useSetDie: vi.fn(),
  useResetDice: () => ({ mutate: vi.fn().mockResolvedValue({ die: 6, replayed: false }), isPending: false }),
  useRoll: vi.fn(),
  useDismissPending: vi.fn(),
}))
vi.mock('../hooks/useSnooze', () => ({ useSnooze: vi.fn() }))
vi.mock('../hooks/useQueue', () => ({
  useMoveToFront: vi.fn(),
  useMoveToBack: vi.fn(),
  useShuffleQueue: vi.fn(),
  useActiveSeriesCount: () => null,
}))
vi.mock('../hooks', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../hooks')>()
  return {
    ...actual,
    useRate: vi.fn(),
  }
})
// SAFETY: vi.mocked() widens to the full hook type; tests only read the mockReturnValue shape and `any` keeps that ergonomic.
// SAFETY: vi.mocked() widens to the full hook type; tests only read the mockReturnValue shape and `any` keeps that ergonomic.
const mockedUseStaleThreads = vi.mocked(useStaleThreads) as any
// SAFETY: vi.mocked() widens to the full hook type; tests only read the mockReturnValue shape and `any` keeps that ergonomic.
const mockedUseRollDieState = vi.mocked(useRollDieState) as any
// SAFETY: vi.mocked() widens to the full hook type; tests only read the mockReturnValue shape and `any` keeps that ergonomic.
const mockedUseRollEligibleIssueIds = vi.mocked(useRollEligibleIssueIds) as any
// SAFETY: vi.mocked() widens to the full hook type; tests only read the mockReturnValue shape and `any` keeps that ergonomic.
const mockedUseRollIssueCards = vi.mocked(useRollIssueCards) as any
// SAFETY: vi.mocked() widens to the full hook type; tests only read the mockReturnValue shape and `any` keeps that ergonomic.
const mockedUseSetDie = vi.mocked(useSetDie) as any
// SAFETY: vi.mocked() widens to the full hook type; tests only read the mockReturnValue shape and `any` keeps that ergonomic.
const mockedUseRoll = vi.mocked(useRoll) as any
// SAFETY: vi.mocked() widens to the full hook type; tests only read the mockReturnValue shape and `any` keeps that ergonomic.
const mockedUseDismissPending = vi.mocked(useDismissPending) as any
// SAFETY: vi.mocked() widens to the full hook type; tests only read the mockReturnValue shape and `any` keeps that ergonomic.
const mockedUseSnooze = vi.mocked(useSnooze) as any
// SAFETY: vi.mocked() widens to the full hook type; tests only read the mockReturnValue shape and `any` keeps that ergonomic.
const mockedUseMoveToFront = vi.mocked(useMoveToFront) as any
// SAFETY: vi.mocked() widens to the full hook type; tests only read the mockReturnValue shape and `any` keeps that ergonomic.
const mockedUseMoveToBack = vi.mocked(useMoveToBack) as any
// SAFETY: vi.mocked() widens to the full hook type; tests only read the mockReturnValue shape and `any` keeps that ergonomic.
const mockedUseShuffleQueue = vi.mocked(useShuffleQueue) as any
// SAFETY: vi.mocked() widens to the full hook type; tests only read the mockReturnValue shape and `any` keeps that ergonomic.
const mockedUseRate = vi.mocked(useRate) as any

beforeEach(() => {
  // The Roll pool is scoped-resource driven; seed the same two snoozed series
  // the offset indicator describes and the die board resolves from its cards.
  writeRollSnoozes([1, 2])
  queryClient.setQueryData(queryKeys.thread.list(), [
    { id: 1, title: 'Saga', series_cover_image_url: null },
    { id: 2, title: 'X-Men', series_cover_image_url: null },
  ])
  mockedUseRollDieState.mockReturnValue({
    data: { die: 6, ladder: [2, 4, 6, 8, 10, 12, 20], default_die: 6, last_roll: null },
    isError: false,
  })
  mockedUseRollEligibleIssueIds.mockReturnValue({
    data: {
      die: 6,
      thread_ids: [1, 2, 3, 4, 5, 6],
      issue_ids: [10, 20, 30, 40, 50, 60],
      pool_reason: 'ready',
      graph_status: 'ok',
    },
    isError: false,
  })
  mockedUseRollIssueCards.mockReturnValue({
    data: {
      items: [1, 2, 3, 4, 5, 6].map((id) => ({
        issue_id: id * 10,
        thread_id: id,
        thread_title: ['Saga', 'X-Men', 'Descender', 'Black Science', 'East of West', 'Monstress'][id - 1],
        issue_number: '1',
      })),
    },
    isFetching: false,
  })
  mockedUseStaleThreads.mockReturnValue({ data: [], refetch: vi.fn().mockResolvedValue(undefined) })
  mockedUseSetDie.mockReturnValue({ mutate: vi.fn(), isPending: false })
  mockedUseRoll.mockReturnValue({ mutate: vi.fn(), isPending: false })
  mockedUseDismissPending.mockReturnValue({ mutate: vi.fn(), isPending: false })
  mockedUseSnooze.mockReturnValue({ mutate: vi.fn(), isPending: false })
  mockedUseMoveToFront.mockReturnValue({ mutate: vi.fn(), isPending: false })
  mockedUseMoveToBack.mockReturnValue({ mutate: vi.fn(), isPending: false })
  mockedUseShuffleQueue.mockReturnValue({ mutate: vi.fn(), isPending: false })
  mockedUseRate.mockReturnValue({ mutate: vi.fn(), isPending: false })
})

afterEach(() => {
  vi.restoreAllMocks()
})

it('renders tooltip for offset indicator when snoozed threads exist', async () => {
  render(
    <ToastProvider>
      <BugReportRestoreProvider>
        <RollPage />
      </BugReportRestoreProvider>
    </ToastProvider>
  )

   // Check that the offset indicator is rendered with tooltip
   expect(await screen.findByText('+2')).toBeInTheDocument()

   // Check that the offset indicator has the cursor-help class (indicating tooltip)
   const offsetIndicator = screen.getByText('+2')
   expect(offsetIndicator).toHaveClass('cursor-help')
   expect(offsetIndicator).toHaveClass('border-b')
   expect(offsetIndicator).toHaveClass('border-dashed')
   expect(offsetIndicator).toHaveClass('border-[var(--theme-border)]')
})

  it('renders tooltips for snoozed offset active text', async () => {
    render(
      <ToastProvider>
        <BugReportRestoreProvider>
          <RollPage />
        </BugReportRestoreProvider>
      </ToastProvider>
    )

    const snoozedIndicator = await screen.findByText('+2')
    expect(snoozedIndicator).toBeInTheDocument()
    expect(snoozedIndicator).toHaveClass('cursor-help')
    expect(snoozedIndicator).toHaveClass('border-b')
    expect(snoozedIndicator).toHaveClass('border-dashed')
    expect(snoozedIndicator).toHaveClass('border-[var(--theme-border)]')

    const offsetActiveText = screen.getByText('offset active')
    expect(offsetActiveText).toBeInTheDocument()
    expect(offsetActiveText).toHaveClass('cursor-help')
    expect(offsetActiveText).toHaveClass('border-b')
    expect(offsetActiveText).toHaveClass('border-dashed')
    expect(offsetActiveText).toHaveClass('border-[var(--theme-border)]')
  })

it('renders tooltip for die indicator', async () => {
  render(
    <ToastProvider>
      <BugReportRestoreProvider>
        <RollPage />
      </BugReportRestoreProvider>
    </ToastProvider>
  )

 // The tiny header miniature die is retired (#6045); the compact die readout
 // keeps the same glossary tooltip affordance.
 const dieText = screen.getAllByText(/^d6$/).find((node) => node.classList.contains('cursor-help'))
 expect(dieText).toBeDefined()
 expect(dieText).toHaveClass('cursor-help')
 expect(dieText).toHaveClass('border-b')
 expect(dieText).toHaveClass('border-dashed')
 expect(dieText).toHaveClass('border-[var(--theme-border)]')
})

it('does not render snoozed indicators when no snoozed threads', async () => {
  
  render(
    <ToastProvider>
      <BugReportRestoreProvider>
        <RollPage />
      </BugReportRestoreProvider>
    </ToastProvider>
  )

  // Should not show the offset indicator or snoozed text
  expect(screen.queryByText('+0')).not.toBeInTheDocument()
  expect(screen.queryByText('snoozed offset active')).not.toBeInTheDocument()
})
