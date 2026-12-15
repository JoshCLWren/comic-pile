import { render, screen } from '@testing-library/react'
import type { ReactNode } from 'react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import '@testing-library/jest-dom'
import RollPage from '../pages/RollPage'
import { useStaleThreads } from '../hooks/useThread'
import {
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

   // The offset is one entry in the Roll status line (#6940), with a tooltip
   expect(await screen.findByText('+2 snoozed offset')).toBeInTheDocument()

   // Check that the offset indicator has the cursor-help class (indicating tooltip)
   const offsetIndicator = screen.getByText('+2 snoozed offset')
   expect(offsetIndicator).toHaveClass('cursor-help')
   expect(offsetIndicator).toHaveClass('border-b')
   expect(offsetIndicator).toHaveClass('border-dashed')
   expect(offsetIndicator).toHaveClass('border-[var(--theme-border)]')
})

  it('keeps the snoozed offset in the single Roll status line (#6940)', async () => {
    render(
      <ToastProvider>
        <BugReportRestoreProvider>
          <RollPage />
        </BugReportRestoreProvider>
      </ToastProvider>
    )

    const statusLine = await screen.findByTestId('roll-status-line')
    expect(statusLine).toContainElement(await screen.findByText('+2 snoozed offset'))
    // The header no longer repeats the offset as a separate label.
    expect(screen.getByTestId('roll-header')).not.toHaveTextContent('offset')
    expect(screen.queryByText('offset active')).not.toBeInTheDocument()
  })

it('renders die help as the compact size trigger description', async () => {
  render(
    <ToastProvider>
      <BugReportRestoreProvider>
        <RollPage />
      </BugReportRestoreProvider>
    </ToastProvider>
  )

 // The desktop ladder and its standalone die gloss are retired (#6937); the
 // compact size trigger carries the same die explanation as its accessible
 // description rather than as a visible cursor-help span.
 const trigger = screen.getByTestId('roll-die-size-trigger')
 expect(trigger).toHaveAccessibleName('Current die d6')
 const describedBy = trigger.getAttribute('aria-describedby')
 expect(describedBy).toBeTruthy()
 const dieHelp = document.getElementById(describedBy!)
 expect(dieHelp).toHaveTextContent('The die picks randomly from the series in play.')
 expect(dieHelp).toHaveTextContent('d2→d4→d6→d8→d10→d12→d20')
 expect(dieHelp).toHaveClass('sr-only')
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
  expect(screen.queryByText(/snoozed offset/)).not.toBeInTheDocument()
  expect(screen.queryByTestId('roll-status-snoozed-offset')).not.toBeInTheDocument()
})
