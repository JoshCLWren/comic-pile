import { render, screen } from '@testing-library/react'
import { clearAllRollPendingSelections, seedRollPendingSelectionFromOffer } from '../state/rollPendingSelection'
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
import {
  useRollDieState,
  useRollEligibleIssueIds,
  useRollIssueCards,
} from '../hooks/useRollResources'
import { writeRollSnoozes } from '../services/api-roll'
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
vi.mock('../hooks/useRoll', () => ({
  useUnsnooze: () => ({ mutate: vi.fn().mockResolvedValue({}), isPending: false }),
  useSetDie: vi.fn(),
  useResetDice: () => ({ mutate: vi.fn().mockResolvedValue({ die: 6, replayed: false }), isPending: false }),
  useRoll: vi.fn(),
  useDismissPending: vi.fn(),
}))
vi.mock('../hooks/useSnooze', () => ({ useSnooze: vi.fn() }))
vi.mock('../hooks/useRollResources', () => ({
  useRollDieState: vi.fn(),
  useRollEligibleIssueIds: vi.fn(),
  useRollIssueCards: vi.fn(),
}))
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
const mockedUseStaleThreads = vi.mocked(useStaleThreads) as any
// SAFETY: the mocked scoped hooks are only driven through mockReturnValue in applyRollFixture.
// eslint-disable-next-line @typescript-eslint/no-explicit-any
const mockedUseRollDieState = vi.mocked(useRollDieState) as any
// eslint-disable-next-line @typescript-eslint/no-explicit-any
const mockedUseRollEligibleIssueIds = vi.mocked(useRollEligibleIssueIds) as any
// eslint-disable-next-line @typescript-eslint/no-explicit-any
const mockedUseRollIssueCards = vi.mocked(useRollIssueCards) as any
// SAFETY: vi.mocked() widens to the full hook type; tests only read the mockReturnValue shape and `any` keeps that ergonomic.
interface RollFixtureThread {
  id: number
  title: string
  issue_id?: number | null
  issue_number?: string | number | null
  cover_image_url?: string | null
  [key: string]: unknown
}

interface RollFixture {
  current_die?: number
  pending_thread_id?: number | null
  last_rolled_result?: number | null
  active_thread?: {
    id: number
    title: string
    issue_id?: number | null
    issue_number?: string | null
    last_rolled_result?: number | null
  } | null
  roll_pool?: RollFixtureThread[]
  snoozed_threads?: RollFixtureThread[]
  pool_reason?: string
  [key: string]: unknown
}

/**
 * Drive the scoped Roll resource mocks (die-state, eligible ids, cards) and
 * the browser-owned pending selection from one former bootstrap fixture.
 */
function applyRollFixture(fixture: RollFixture): void {
  const die = fixture.current_die ?? 6
  const pool = fixture.roll_pool ?? []
  mockedUseRollDieState.mockReturnValue({
    data: { die, ladder: [2, 4, 6, 8, 10, 12, 20], default_die: 6, last_roll: null },
  })
  mockedUseRollEligibleIssueIds.mockReturnValue({
    data: {
      die,
      issue_ids: pool.map((thread) => thread.issue_id ?? thread.id),
      thread_ids: pool.map((thread) => thread.id),
      pool_reason: fixture.pool_reason ?? 'ready',
    },
  })
  mockedUseRollIssueCards.mockReturnValue({
    data: {
      items: pool.map((thread) => ({
        issue_id: thread.issue_id ?? thread.id,
        thread_id: thread.id,
        thread_title: thread.title,
        issue_number: String(thread.issue_number ?? '1'),
        status: 'unread',
        has_confirmed_identity: false,
        mapping_state: 'unresolved',
        cover_image_url: thread.cover_image_url ?? null,
      })),
    },
  })
  writeRollSnoozes((fixture.snoozed_threads ?? []).map((thread) => thread.id))
  if (fixture.pending_thread_id) {
    const pendingThread = pool.find((thread) => thread.id === fixture.pending_thread_id)
    seedRollPendingSelectionFromOffer(null, {
      thread_id: fixture.pending_thread_id,
      title: fixture.active_thread?.title ?? pendingThread?.title,
      issue_id: fixture.active_thread?.issue_id ?? pendingThread?.issue_id ?? null,
      issue_number: fixture.active_thread?.issue_number ?? (pendingThread?.issue_number != null ? String(pendingThread.issue_number) : null),
      result: fixture.last_rolled_result ?? fixture.active_thread?.last_rolled_result ?? null,
    })
  } else {
    clearAllRollPendingSelections()
  }
}

const mockedUseRollBootstrap: {
  mockReturnValue: (value: { data: RollFixture; [key: string]: unknown }) => void
  mockClear: () => void
} = {
  mockReturnValue: (value) => {
    applyRollFixture(value.data)
  },
  mockClear: () => undefined,
}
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
  const mockBootstrapData = {
    current_die: 6,
    last_rolled_result: null,
    manual_die: null,
    pending_thread_id: null,
    active_thread: null,
    snoozed_threads: [
      { id: 1, title: 'Saga' },
      { id: 2, title: 'X-Men' },
    ],
    snoozed_count: 2,
    roll_pool: [
      { id: 1, title: 'Saga' },
      { id: 2, title: 'X-Men' },
      { id: 3, title: 'Descender' },
      { id: 4, title: 'Black Science' },
      { id: 5, title: 'East of West' },
      { id: 6, title: 'Monstress' },
      { id: 7, title: 'Paper Girls' },
    ],
  }
  mockedUseRollBootstrap.mockReturnValue({
    data: mockBootstrapData,
    refetch: vi.fn(),
    isPending: false,
    isError: false,
    error: null,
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
   expect(screen.getByText('+2')).toBeInTheDocument()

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

    const snoozedIndicator = screen.getByText('+2')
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
  mockedUseRollBootstrap.mockReturnValue({
    data: {
      current_die: 6,
      last_rolled_result: null,
      manual_die: null,
      pending_thread_id: null,
      active_thread: null,
      snoozed_threads: [],
      snoozed_count: 0,
      roll_pool: [
        { id: 1, title: 'Saga' },
        { id: 2, title: 'X-Men' },
        { id: 3, title: 'Descender' },
        { id: 4, title: 'Black Science' },
        { id: 5, title: 'East of West' },
        { id: 6, title: 'Monstress' },
        { id: 7, title: 'Paper Girls' },
      ],
    },
    refetch: vi.fn(),
    isPending: false,
    isError: false,
    error: null,
  })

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
