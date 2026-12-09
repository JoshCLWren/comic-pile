import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import RollPage from '../pages/RollPage'
import { ToastProvider } from '../contexts/ToastProvider'
import { writeRollSnoozes } from '../services/api-roll'

// SAFETY: Hoisted bootstrap modal state holds nullable manualDie; null represents automatic die mode in the fixture.
const state = vi.hoisted(() => ({ setDiePending: false, manualDie: null as number | null }))
const spies = vi.hoisted(() => ({
  list: vi.fn(), refetch: vi.fn(), navigate: vi.fn(), setDie: vi.fn(), clearDie: vi.fn(),
}))

vi.mock('react-router-dom', () => ({ useNavigate: () => spies.navigate }))
vi.mock('../contexts/useBugReportRestore', () => ({
  useBugReportRestore: () => ({ setRestoreAction: vi.fn(), clearRestoreAction: vi.fn() }),
}))
vi.mock('../hooks/useRollBootstrap', () => ({
  useRollBootstrap: () => ({
    data: {
      current_die: 6,
      manual_die: state.manualDie,
      last_rolled_result: null,
      pending_thread_id: null,
      active_thread: null,
      roll_pool: [{ id: 1, title: 'Saga' }],
      snoozed_threads: [{ id: 2, title: 'Watchmen' }],
      snoozed_count: 1,
    },
    refetch: spies.refetch,
    isPending: false,
    isError: false,
    error: null,
  }),
}))
vi.mock('../hooks/useRoll', () => ({
  useUnsnooze: () => ({ mutate: vi.fn().mockResolvedValue({}), isPending: false }),
  useSetDie: () => ({ mutate: spies.setDie, isPending: state.setDiePending }),
  useResetDice: () => ({ mutate: vi.fn().mockResolvedValue({ die: 6, replayed: false }), isPending: false }),
  useRoll: () => ({ mutate: vi.fn(), isPending: false }),
  useDismissPending: () => ({ mutate: vi.fn(), isPending: false }),
}))
vi.mock('../hooks/useSnooze', () => ({
  useSnooze: () => ({ mutate: vi.fn(), isPending: false }),
  useUnsnooze: () => ({ mutate: vi.fn(), isPending: false }),
}))
vi.mock('../hooks/useQueue', () => ({
  useMoveToFront: () => ({ mutate: vi.fn(), isPending: false }),
  useMoveToBack: () => ({ mutate: vi.fn(), isPending: false }),
  useShuffleQueue: () => ({ mutate: vi.fn(), isPending: false }),
  useActiveSeriesCount: () => null,
  useRestoreExclusionGroup: () => ({ mutate: vi.fn(), isPending: false, isError: false }),
}))
vi.mock('../hooks', () => ({ useRate: () => ({ mutate: vi.fn(), isPending: false }) }))
vi.mock('../services/api-threads', () => ({ threadsApi: { list: spies.list } }))
vi.mock('../services/api', () => ({
  threadsApi: {
    list: spies.list,
  },
  dependenciesApi: {
    getConnectedThreads: vi.fn().mockResolvedValue({ connected_threads: [] }),
    getBlockingInfo: vi.fn().mockResolvedValue({ blocking_reasons: [] }),
  },
}))
vi.mock('../services/api-reading-orders', () => ({
  readingOrdersApi: { getForThread: vi.fn().mockResolvedValue({ reading_orders: [] }) },
}))
vi.mock('../components/LazyDice3D', () => ({
  default: ({ onRollComplete }: { onRollComplete?: () => void }) => (
    <button type="button" onClick={onRollComplete}>complete dice</button>
  ),
}))
vi.mock('../components/Tooltip', () => ({ default: ({ children }: { children: React.ReactNode }) => <>{children}</> }))
vi.mock('../components/GlossaryLink', () => ({ default: ({ children }: { children: React.ReactNode }) => <>{children}</> }))
vi.mock('../components/Modal', () => ({
  default: ({ isOpen, title, children, onClose }: { isOpen: boolean; title: string; children: React.ReactNode; onClose: () => void }) =>
    isOpen ? <section><h2>{title}</h2><button type="button" onClick={onClose}>close modal</button>{children}</section> : null,
}))
vi.mock('../components/DirectReadIssuePanel', () => ({
  DirectReadIssuePanel: ({ threadTitle, onCancel }: { threadTitle: string; onCancel?: () => void }) => <div>Direct issue card for {threadTitle}<button type="button" onClick={onCancel}>Cancel reading</button></div>,
}))
vi.mock('../components/MigrationDialog', () => ({ default: () => null }))
vi.mock('../components/SimpleMigrationDialog', () => ({ default: () => null }))
vi.mock('../pages/RollPage/components/ThreadPool', () => ({
  // Keep the single hero die mounted: the board/carousel slot is retired
  // (#6045), but the renderer callback still belongs to the page die button.
  ThreadPool: ({ presentation }: { presentation?: { dieSlot?: React.ReactNode } }) => (
    <div>pool{presentation?.dieSlot}</div>
  ),
}))
vi.mock('../pages/RollPage/components/RatingView', () => ({ RatingView: () => <div>rating</div> }))

describe('RollPage bootstrap modal coverage', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    writeRollSnoozes([])
    state.setDiePending = false
    state.manualDie = null
    spies.list.mockResolvedValue({
      threads: [{ id: 1, title: 'Saga', status: 'active' }],
      next_page_token: null,
    })
    spies.setDie.mockResolvedValue(undefined)
    spies.clearDie.mockResolvedValue(undefined)
    spies.refetch.mockResolvedValue({})
  })

  it('loads override choices, renders active and snoozed groups, and completes the dice callback', async () => {
    const user = userEvent.setup()
    // The snoozed group is browser-cookie-scoped: seed the cookie so the
    // scoped resolution finds Watchmen, exactly as the page's production path does.
    writeRollSnoozes([2])
    spies.list.mockResolvedValue({
      threads: [{ id: 1, title: 'Saga', status: 'active' }, { id: 2, title: 'Watchmen', status: 'active' }],
      next_page_token: null,
    })
    render(
      <ToastProvider>
        <RollPage />
      </ToastProvider>
    )

    // The renderer canvas is aria-hidden; the mocked settle callback is a
    // decorative test hook inside it, so address it by text, not by role.
    fireEvent.click(screen.getAllByText('complete dice')[0]!)
    await user.click(screen.getByRole('button', { name: 'Pick manually' }))

    await waitFor(() => expect(spies.list).toHaveBeenCalled())
    const picker = screen.getByRole('combobox')
    await user.click(picker)
    expect(await screen.findByRole('option', { name: 'Saga' })).toBeInTheDocument()
    expect(await screen.findByRole('option', { name: 'Watchmen' })).toBeInTheDocument()

    await user.click(screen.getByRole('option', { name: 'Saga' }))
    await user.click(screen.getByRole('button', { name: 'Open issue card' }))

    // Both entry points now land on the same candidate action surface. Only an
    // explicit read handoff from that surface opens the #6030 manual reader.
    expect(screen.getByRole('heading', { name: 'Saga' })).toBeInTheDocument()
    expect(screen.queryByTestId('manual-rating-workspace')).not.toBeInTheDocument()
    await user.click(await screen.findByRole('button', { name: 'Read in the reader' }))
    expect(screen.getByTestId('manual-rating-workspace')).toHaveTextContent('Direct issue card for Saga')
    await waitFor(() => expect(screen.queryByRole('heading', { name: 'Pick manually' })).not.toBeInTheDocument())
  })

  it('opens the manual picker without a pending-offer mutation and retains die selection', async () => {
    state.manualDie = 6
    const user = userEvent.setup()
    render(
      <ToastProvider>
        <RollPage />
      </ToastProvider>
    )

    await user.click(screen.getByRole('button', { name: 'Pick manually' }))
    expect(screen.getByRole('button', { name: 'Open issue card' })).toBeDisabled()
    await user.click(screen.getByRole('button', { name: 'close modal' }))
    expect(screen.queryByRole('heading', { name: 'Pick manually' })).not.toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: /^current die d6$/i }))
    expect(screen.getByRole('heading', { name: 'Select Die' })).toBeInTheDocument()
    const d8Buttons = screen.getAllByRole('button', { name: 'd8' })
    await user.click(d8Buttons[d8Buttons.length - 1]!)
    await waitFor(() => expect(spies.setDie).toHaveBeenCalledWith(8))
    await waitFor(() => expect(screen.queryByRole('heading', { name: 'Select Die' })).not.toBeInTheDocument())
  })
})
