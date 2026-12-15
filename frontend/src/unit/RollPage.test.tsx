import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, expect, it, vi } from 'vitest'
import RollPage from '../pages/RollPage'
import {
  useRollDieState,
  useRollEligibleIssueIds,
  useRollIssueCards,
} from '../hooks/useRollResources'
import { useBugReportRestore } from '../contexts/useBugReportRestore'
import { ToastProvider } from '../contexts/ToastProvider'
import {
  useRoll,
  useSetDie,
} from '../hooks/useRoll'
import { useSnooze } from '../hooks/useSnooze'
import { useMoveToBack, useMoveToFront, useShuffleQueue } from '../hooks/useQueue'
import { useRate } from '../hooks'
import { useResetDice } from '../hooks/useRoll'
import { threadsApi } from '../services/api-threads'
import { createRollApi, readRollSnoozes, writeRollSnoozes } from '../services/api-roll'
import type { RollResourcesApi } from '../services/rollResourcesApi'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import { createHttpClientStub } from './httpClientStub'
import { cast } from '../utils/cast'
import { chooseRollMoreAction, pickRollMoreAction } from './rollMoreActionsTestUtils'

const navigateSpy = vi.fn()

vi.mock('react-router-dom', async () => {
  const actual = await vi.importActual('react-router-dom')
  return { ...actual, useNavigate: () => navigateSpy }
})

vi.mock('../components/LazyDice3D', () => ({
  default: ({ sides }: { sides: number }) => <div data-testid="lazy-dice" data-sides={sides} />,
}))

vi.mock('../components/GlossaryLink', () => ({
  default: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}))

vi.mock('../hooks/useRollResources', () => ({
  useRollDieState: vi.fn(),
  useRollEligibleIssueIds: vi.fn(),
  useRollIssueCards: vi.fn(),
}))
vi.mock('../contexts/useBugReportRestore', () => ({ useBugReportRestore: vi.fn() }))
vi.mock('../hooks/useRoll', () => ({
  useUnsnooze: () => ({ mutate: vi.fn().mockResolvedValue({}), isPending: false }),
  useSetDie: vi.fn(),
  useResetDice: vi.fn(() => ({ mutate: vi.fn().mockResolvedValue({ die: 6, replayed: false }), isPending: false })),
  useRoll: vi.fn(),
}))
vi.mock('../hooks/useSnooze', () => ({ useSnooze: vi.fn() }))
vi.mock('../hooks/useQueue', () => ({
  useMoveToFront: vi.fn(),
  useMoveToBack: vi.fn(),
  useShuffleQueue: vi.fn(),
  useActiveSeriesCount: () => null,
  useRestoreExclusionGroup: vi.fn(),
}))
vi.mock('../hooks', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../hooks')>()
  return { ...actual, useRate: vi.fn(), useResetDice: vi.fn() }
})
vi.mock('../services/api-reading-orders', () => ({
  readingOrdersApi: { getForThread: vi.fn().mockResolvedValue({ reading_orders: [] }) },
}))
vi.mock('../services/api-threads', () => ({
  threadsApi: {
    list: vi.fn().mockResolvedValue({ threads: [], next_page_token: null }),
  },
}))
vi.mock('../services/api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../services/api')>()
  return {
    ...actual,
    threadsApi: {
      list: vi.fn().mockResolvedValue({ threads: [], next_page_token: null }),
    },
    dependenciesApi: {
      getBlockingInfo: vi.fn().mockResolvedValue({ blocking_reasons: [] }),
      getConnectedThreads: vi.fn().mockResolvedValue({ connected_threads: [] }),
    },
  }
})

// SAFETY: vi.mocked returns a typed mock whose mockReturnValue surface matches the hook; cast preserves the mock call API.
// SAFETY: Same mock-shape widening for the scoped resource hooks; safe because the test only reads their return objects.
const mockedUseRollEligibleIssueIds = cast<ReturnType<typeof vi.fn>>(vi.mocked(useRollEligibleIssueIds))
const mockedUseRollIssueCards = cast<ReturnType<typeof vi.fn>>(vi.mocked(useRollIssueCards))
const mockedUseRollDieState = cast<ReturnType<typeof vi.fn>>(vi.mocked(useRollDieState))
// SAFETY: Same mock-shape widening for the restore hook; safe because the test only reads the mocked return object.
const mockedUseBugReportRestore = cast<ReturnType<typeof vi.fn>>(vi.mocked(useBugReportRestore))

function renderRollPage() {
  return render(
    <ToastProvider>
      <RollPage />
    </ToastProvider>
  )
}

/** The retired board/gallery is replaced by a compact candidate picker (#6045). */
function openCandidates() {
  fireEvent.click(screen.getByTestId('roll-candidates-trigger'))
}

beforeEach(() => {
  vi.clearAllMocks()
  writeRollSnoozes([])
  mockedUseRollDieState.mockReturnValue({
    data: { die: 6, ladder: [2, 4, 6, 8, 10, 12, 20], default_die: 6, last_roll: null },
  })
  mockedUseRollEligibleIssueIds.mockReturnValue({
    data: { die: 6, thread_ids: [1, 2], issue_ids: [101, 201], pool_reason: 'ready', graph_status: 'ok' },
  })
  mockedUseRollIssueCards.mockReturnValue({
    data: {
      items: [
        { issue_id: 101, thread_id: 1, thread_title: 'Saga', issue_number: '1', status: 'unread', mapping_state: 'unmapped', has_confirmed_identity: false, cover_image_url: null },
        { issue_id: 201, thread_id: 2, thread_title: 'X-Men', issue_number: '1', status: 'unread', mapping_state: 'unmapped', has_confirmed_identity: false, cover_image_url: null },
      ],
    },
  })
    mockedUseBugReportRestore.mockReturnValue({
    setRestoreAction: vi.fn(),
    clearRestoreAction: vi.fn(),
    restoreLastView: vi.fn(),
  })

  // SAFETY: Test stub for useSetDie; stub shape matches the hook's mutation return and is only read for isPending/mutate.
  vi.mocked(useSetDie).mockReturnValue(cast<ReturnType<typeof useSetDie>>({ mutate: vi.fn(), isPending: false }))
  // SAFETY: Test stub for useRoll; minimal stub preserves the mutation contract used by the component.
  vi.mocked(useRoll).mockReturnValue(cast<ReturnType<typeof useRoll>>({ mutate: vi.fn(), isPending: false }))
  // SAFETY: Test stub for useSnooze; stub matches the hook's mutation surface.
  vi.mocked(useSnooze).mockReturnValue(cast<ReturnType<typeof useSnooze>>({ mutate: vi.fn(), isPending: false }))
  // SAFETY: Test stub for useMoveToFront; minimal shape covers the exercised mutation.
  vi.mocked(useMoveToFront).mockReturnValue(cast<ReturnType<typeof useMoveToFront>>({ mutate: vi.fn(), isPending: false }))
  // SAFETY: Test stub for useMoveToBack; cast preserves the hook's return contract for the test.
  vi.mocked(useMoveToBack).mockReturnValue(cast<ReturnType<typeof useMoveToBack>>({ mutate: vi.fn(), isPending: false }))
  // SAFETY: Test stub for useShuffleQueue; stub is sufficient for the rendered harness.
  vi.mocked(useShuffleQueue).mockReturnValue(cast<ReturnType<typeof useShuffleQueue>>({ mutate: vi.fn(), isPending: false }))
  // SAFETY: Test stub for useRate; cast is safe because only mutate/isPending are read.
  vi.mocked(useRate).mockReturnValue(cast<ReturnType<typeof useRate>>({ mutate: vi.fn(), isPending: false }))
  vi.mocked(useResetDice).mockReturnValue(cast<ReturnType<typeof useResetDice>>({ mutate: vi.fn().mockResolvedValue({ die: 6, replayed: false }), isPending: false }))
})

it('renders the bounded scoped pool without Collections state', () => {
  renderRollPage()

  expect(screen.getByText('Roll')).toBeInTheDocument()
  openCandidates()
  expect(screen.getByLabelText(/2 in play, 2 mapped results/i)).toBeInTheDocument()
  expect(screen.getByRole('button', { name: /Die face \d+: Saga/i })).toBeInTheDocument()
  expect(screen.getByRole('button', { name: /Die face \d+: X-Men/i })).toBeInTheDocument()
  expect(screen.queryByText(/collection/i)).not.toBeInTheDocument()
})

it('renders the scoped eligible order and passes browser snoozes to the resource (#4719)', () => {
  writeRollSnoozes([99])
  mockedUseRollEligibleIssueIds.mockReturnValue({
    data: { die: 6, issue_ids: [201], thread_ids: [2], pool_reason: 'ready' },
  })

  renderRollPage()

  // The scoped endpoint owns which bootstrap faces are in play and their
  // order. Bootstrap still supplies each face's title/metadata.
  expect(mockedUseRollEligibleIssueIds).toHaveBeenCalledWith([99])
  openCandidates()
  expect(screen.getByLabelText(/1 in play, 1 mapped result/i)).toBeInTheDocument()
  expect(screen.getByRole('button', { name: /Die face \d+: X-Men/i })).toBeInTheDocument()
  expect(screen.queryByRole('button', { name: /Die face \d+: Saga/i })).not.toBeInTheDocument()
})

it('drives the pool cutoff and 3D die from scoped die-state when present (#4719)', () => {
  mockedUseRollDieState.mockReturnValue({
    data: { die: 2, ladder: [2, 4, 6, 8, 10, 12, 20], default_die: 6, last_roll: null },
  })
  mockedUseRollEligibleIssueIds.mockReturnValue({
    data: { die: 2, thread_ids: [1, 2], issue_ids: [101, 201], pool_reason: 'ready', graph_status: 'ok' },
  })

  renderRollPage()

  // Scoped die 2 bounds the visible pool and both rendered dice use the
  // scoped sides.
  openCandidates()
  expect(screen.getByLabelText(/2 in play, 2 mapped results/i)).toBeInTheDocument()
  expect(screen.getByRole('button', { name: /Die face \d+: Saga/i })).toBeInTheDocument()
  expect(screen.getByRole('button', { name: /Die face \d+: X-Men/i })).toBeInTheDocument()
  expect(screen.queryByRole('button', { name: /Die face \d+: Runaways/i })).not.toBeInTheDocument()
  const dice = screen.getAllByTestId('lazy-dice')
  expect(dice.length).toBeGreaterThan(0)
  for (const die of dice) {
    expect(die).toHaveAttribute('data-sides', '2')
  }
})

it('requests one scoped card batch and prefers its title and issue number (#4719)', () => {
    mockedUseRollEligibleIssueIds.mockReturnValue({
    data: { die: 6, issue_ids: [11], thread_ids: [1], pool_reason: 'ready' },
  })
  mockedUseRollIssueCards.mockReturnValue({
    data: {
      items: [{
        issue_id: 11,
        thread_id: 1,
        thread_title: 'Canonical card title',
        issue_number: '9',
        status: 'unread',
        has_confirmed_identity: true,
        mapping_state: 'confirmed',
      }],
    },
  })

  renderRollPage()

  openCandidates()
  expect(mockedUseRollIssueCards).toHaveBeenCalledWith([11])
  expect(
    screen.getByRole('button', { name: /Die face \d+: Canonical card title, issue 9/i }),
  ).toBeInTheDocument()
  expect(
    screen.queryByRole('button', { name: /Die face \d+: Bootstrap title/i }),
  ).not.toBeInTheDocument()
})

it('renders the scoped pool reason for the empty-pool copy (#4719)', () => {
    mockedUseRollEligibleIssueIds.mockReturnValue({
    data: { die: 6, issue_ids: [], thread_ids: [], pool_reason: 'all_completed' },
  })
  mockedUseRollIssueCards.mockReturnValue({ data: { items: [] } })

  renderRollPage()

  // An explicitly empty scoped result means zero eligible faces, and the
  // scoped reason owns the empty-pool copy.
  expect(screen.getByText('Every series is completed')).toBeInTheDocument()
  expect(screen.queryByText(/waiting on earlier issues/i)).not.toBeInTheDocument()
})

it('ignores retired diagnostic reports while retaining the active pool (#4441)', () => {
  
  renderRollPage()

  expect(screen.queryByText('287 series waiting for earlier issues')).not.toBeInTheDocument()
  expect(screen.queryByText('23 series out of the roll pool')).not.toBeInTheDocument()
  expect(screen.queryByText('2 series waiting for earlier issues')).not.toBeInTheDocument()
  expect(screen.queryByText('1 series out of the roll pool')).not.toBeInTheDocument()
  expect(screen.getByLabelText(/2 in play, 2 mapped results/i)).toBeInTheDocument()
})

it('opens the unified exact-issue action surface from a pool item', async () => {
  const user = userEvent.setup()
  renderRollPage()

  openCandidates()
  await user.click(screen.getByRole('button', { name: /Die face \d+: Saga/i }))

  expect(screen.getByTestId('roll-candidate-actions-modal')).toBeInTheDocument()
  expect(screen.getByText('Move to Front')).toBeInTheDocument()
  expect(screen.getByText('Move to Back')).toBeInTheDocument()
  expect(screen.getByText('Snooze')).toBeInTheDocument()
  expect(screen.getByText('Edit Series')).toBeInTheDocument()
})

it('loads every active override page only after the modal opens', async () => {
  const user = userEvent.setup()
  // SAFETY: Mocked threadsApi.list payload matches the paginated thread shape exercised by the test; the cast narrows the literal to the API response type.
  vi.mocked(threadsApi.list)
    .mockResolvedValueOnce(cast<Awaited<ReturnType<typeof threadsApi.list>>>({
      threads: [{ id: 9, title: 'First Choice', status: 'active' }],
      next_page_token: 'page-2',
    }))
    // SAFETY: Second page uses the same paginated shape; safe because only threads/next_page_token are read.
    .mockResolvedValueOnce(cast<Awaited<ReturnType<typeof threadsApi.list>>>({
      threads: [{ id: 10, title: 'Second Choice', status: 'active' }],
      next_page_token: null,
    }))

  renderRollPage()
  expect(threadsApi.list).not.toHaveBeenCalled()

  await pickRollMoreAction(user, 'Pick manually')

  await waitFor(() => expect(threadsApi.list).toHaveBeenCalledTimes(2))
  expect(threadsApi.list).toHaveBeenNthCalledWith(1, { page_size: 200 }, undefined)
  expect(threadsApi.list).toHaveBeenNthCalledWith(2, { page_size: 200 }, 'page-2')
  expect(await screen.findByRole('option', { name: 'First Choice' })).toBeInTheDocument()
  expect(await screen.findByRole('option', { name: 'Second Choice' })).toBeInTheDocument()
})

it('uses the scoped die in the die-size selector (#4719)', async () => {
  const user = userEvent.setup()
    mockedUseRollDieState.mockReturnValue({
    data: { die: 2, ladder: [2, 4, 6, 8, 10, 12, 20], default_die: 6, last_roll: null },
    isError: false,
  })

  renderRollPage()
  await user.click(screen.getByRole('button', { name: /^current die d2$/i }))
  const sizeMenu = await screen.findByRole('menu', { name: /^current die d2$/i })
  expect(within(sizeMenu).getByRole('menuitemradio', { name: 'd2' })).toHaveAttribute(
    'aria-checked',
    'true',
  )
  // Size selection is its own menu (#6937), never the Reset Dice dialog.
  expect(screen.queryByRole('dialog', { name: 'Select Die' })).toBeNull()
  for (const die of screen.getAllByTestId('lazy-dice')) {
    expect(die).toHaveAttribute('data-sides', '2')
  }
})

it('keeps the last committed die after a scoped refetch error, never a fabricated d6 (#6029)', async () => {
  const user = userEvent.setup()
    // TanStack retains the last committed die (writes seed it) alongside
  // isError on a failed refetch. The page shows that die, not a fabricated d6.
  mockedUseRollDieState.mockReturnValue({
    data: { die: 2, ladder: [2, 4, 6, 8, 10, 12, 20], default_die: 6, last_roll: null },
    isError: true,
  })

  renderRollPage()
  await user.click(screen.getByRole('button', { name: /^current die d2$/i }))
  const sizeMenu = await screen.findByRole('menu', { name: /^current die d2$/i })
  expect(within(sizeMenu).getByRole('menuitemradio', { name: 'd2' })).toHaveAttribute(
    'aria-checked',
    'true',
  )
  for (const die of screen.getAllByTestId('lazy-dice')) {
    expect(die).toHaveAttribute('data-sides', '2')
  }
})

it('names the die-size trigger for the event-derived die without an Auto mode (#4353)', async () => {
  const user = userEvent.setup()
  renderRollPage()

  const dieControl = screen.getByRole('button', { name: /^current die d6$/i })
  expect(dieControl).not.toHaveTextContent('Auto')
  await user.click(dieControl)
  const sizeMenu = await screen.findByRole('menu', { name: /^current die d6$/i })
  expect(within(sizeMenu).queryByRole('menuitemradio', { name: /^auto$/i })).not.toBeInTheDocument()
  expect(screen.queryByRole('dialog', { name: 'Select Die' })).toBeNull()
})

it('shows a retry action when the scoped Roll load fails', async () => {
  const user = userEvent.setup()
  const invalidate = vi.spyOn(queryClient, 'invalidateQueries').mockResolvedValue()
  mockedUseRollDieState.mockReturnValue({ data: undefined })
  mockedUseRollEligibleIssueIds.mockReturnValue({
    data: undefined,
    isError: true,
    error: new Error('pool unavailable'),
    isFetching: false,
    failureCount: 1,
  })

  renderRollPage()
  expect(screen.getByText('Session Error')).toBeInTheDocument()

  await user.click(screen.getByRole('button', { name: 'Retry' }))
  expect(invalidate).toHaveBeenCalledWith(
    { queryKey: queryKeys.roll.eligibleIssueIdsAll() },
    { throwOnError: true },
  )
  invalidate.mockRestore()
})

async function setupRealResetHarness(emptyPool: boolean) {
  let currentDie = 20
  const rollClient = createHttpClientStub()
  rollClient.post.mockImplementation(async (path: string) => {
    if (path === '/v2/roll/reset') {
      currentDie = 6
      return { die: 6, replayed: false }
    }
    return {}
  })
  const resetApi = createRollApi(rollClient)
  globalThis.sessionStorage?.removeItem('comicpile:roll:pending-reset')
  writeRollSnoozes([1])

  const resourcesApi: RollResourcesApi = {
    dieState: vi.fn(async () => ({
      die: currentDie,
      ladder: [2, 4, 6, 8, 10, 12, 20],
      default_die: 6,
      last_roll: null,
    })),
    eligibleIssueIds: vi.fn(async (_snoozed: readonly number[] = []) => ({
      die: currentDie,
      issue_ids: [101],
      thread_ids: [1],
      pool_reason: 'ready' as const,
      graph_status: 'ok' as const,
      face_plan: { die: currentDie, comic_count: 1, requires_roll: false, resolving_faces: [1], faces: [{ number: 1, kind: 'comic' as const, thread_id: 1, issue_id: 101 }] },
    })),
    issueCards: vi.fn(async (issueIds: readonly number[]) => ({
      items: issueIds.map((issueId) => ({
        issue_id: issueId,
        thread_id: issueId / 100,
        thread_title: issueId === 101 ? 'Saga' : `Series ${issueId}`,
        issue_number: '1',
        has_confirmed_identity: false,
        mapping_state: 'unmapped',
        status: 'unread',
      })),
    })),
    switchPrerequisite: vi.fn(),
  }
  const realRollHooks = await vi.importActual<typeof import('../hooks/useRoll')>('../hooks/useRoll')
  const realResources = await vi.importActual<typeof import('../hooks/useRollResources')>(
    '../hooks/useRollResources',
  )
  vi.mocked(useResetDice).mockImplementation(() => realRollHooks.useResetDice(resetApi))
  mockedUseRollDieState.mockImplementation(() => realResources.useRollDieState(resourcesApi))
  mockedUseRollEligibleIssueIds.mockImplementation((snoozed?: readonly number[]) =>
    realResources.useRollEligibleIssueIds(snoozed, resourcesApi),
  )
  mockedUseRollIssueCards.mockImplementation((ids: readonly number[]) =>
    realResources.useRollIssueCards(ids, resourcesApi),
  )

  const rollMutate = vi.fn()
  const rateMutate = vi.fn()
  vi.mocked(useRoll).mockReturnValue(cast<ReturnType<typeof useRoll>>({ mutate: rollMutate, isPending: false }))
  vi.mocked(useRate).mockReturnValue(cast<ReturnType<typeof useRate>>({ mutate: rateMutate, isPending: false }))
    queryClient.setQueryData(queryKeys.roll.dieState(), {
    die: 20, ladder: [2, 4, 6, 8, 10, 12, 20], default_die: 6, last_roll: null,
  })
  if (emptyPool) {
    queryClient.setQueryData(queryKeys.roll.eligibleIssueIds([1]), {
      die: 20, issue_ids: [], thread_ids: [], pool_reason: 'ready',
    })
  }
  return { rollClient, resourcesApi, rollMutate, rateMutate }
}

function expectRealResetEffects(
  harness: Awaited<ReturnType<typeof setupRealResetHarness>>,
): void {
  expect(harness.rollClient.post).toHaveBeenCalledWith(
    '/v2/roll/reset',
    expect.objectContaining({ idempotency_key: expect.stringMatching(/^roll-[0-9a-f]{32}$/) }),
  )
  expect(harness.rollClient.post).toHaveBeenCalledTimes(1)
  expect(readRollSnoozes()).toEqual([])
  expect(harness.resourcesApi.eligibleIssueIds).toHaveBeenCalled()
  expect(harness.rollMutate).not.toHaveBeenCalled()
  expect(harness.rateMutate).not.toHaveBeenCalled()
}

it('recovers the real reset flow from browser-only snoozes at zero choice without reading, rating or rewriting history', async () => {
  const harness = await setupRealResetHarness(true)

  renderRollPage()

  expect(mockedUseRollEligibleIssueIds).toHaveBeenCalledWith([1])
  expect(screen.getByText('Every series is snoozed')).toBeInTheDocument()
  const resetButton = screen.getByTestId('reset-dice-zero-choice')
  expect(resetButton).not.toBeDisabled()

  fireEvent.click(resetButton)

  await waitFor(() =>
    expect(screen.getByTestId('roll-candidates-trigger')).toHaveTextContent(/Candidates \(1\)/),
  )
  openCandidates()
  await waitFor(() => expect(screen.getByRole('button', { name: /Die face \d+: Saga/i })).toBeInTheDocument())
  expect(screen.getByRole('button', { name: /current die d6/i })).toBeInTheDocument()
  expectRealResetEffects(harness)
})

it('recovers the idle Roll reset action from the die modal with the real reset mutation', async () => {
  const harness = await setupRealResetHarness(false)

  renderRollPage()
  await waitFor(() =>
    expect(screen.getByTestId('roll-candidates-trigger')).toHaveTextContent(/Candidates \(1\)/),
  )
  openCandidates()
  expect(screen.getByRole('button', { name: /Die face \d+: Saga/i })).toBeInTheDocument()
  expect(screen.queryByText('Every series is snoozed')).not.toBeInTheDocument()

  // Reset Dice (not the size selector, #6937) is the path into this dialog,
  // from the More Roll actions menu (#6939).
  chooseRollMoreAction('Reset Dice')
  const dieModal = screen.getByRole('dialog', { name: 'Select Die' })
  const resetButton = within(dieModal).getByTestId('reset-dice')
  expect(resetButton).not.toBeDisabled()
  fireEvent.click(resetButton)

  await waitFor(() => expect(screen.getByRole('button', { name: /current die d6/i })).toBeInTheDocument())
  expectRealResetEffects(harness)
})
