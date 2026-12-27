import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { vi } from 'vitest'
import { renderHook } from '../../test/renderWithQueryClient'
import { useRollRating } from '../../pages/RollPage/useRollRating'
import type { RollPageState, RollPageStateSetters } from '../../pages/RollPage/useRollPageState'
import type { RatingThread, ThreadMetadata } from '../../pages/RollPage/types'
import {
  useRollPendingSelectionController,
  type RollPendingSelectionController,
} from '../../state/rollPendingSelection'

export const ACTIVE_THREAD: RatingThread = {
  id: 1,
  title: 'Saga',
  issues_remaining: 5,
  total_issues: 10,
  queue_position: 0,
  issue_id: 100,
}

export const THREAD_METADATA: ThreadMetadata = {
  title: 'Test Thread',
  id: 1,
  thread_id: 1,
  issues_remaining: 5,
  queue_position: 1,
}

export function createWrapper() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return function Wrapper({ children }: { children: React.ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
}

export function mockState(overrides: Partial<RollPageState & RollPageStateSetters> = {}): RollPageState & RollPageStateSetters {
  return {
    isRolling: false,
    rolledResult: null,
    selectedThreadId: null,
    isOverrideOpen: false,
    overrideThreadId: '',
    overrideErrorMessage: '',
    snoozedExpanded: false,
    isDieModalOpen: false,
    isSetCurrentIssueOpen: false,
    selectedThread: null,
    isActionSheetOpen: false,
    isDirectReadOpen: false,
    openLayers: [],
    activeRatingThread: null,
    showMigrationDialog: false,
    threadToMigrate: null,
    showSimpleMigration: false,
    isRatingView: false,
    isShuffleOpen: false,
    shuffleError: '',
    rating: 3.0,
    errorMessage: '',
    suppressPendingAutoOpenRef: { current: false },
    rollIntervalRef: { current: null },
    rollTimeoutRef: { current: null },
    setIsRolling: vi.fn(),
    setRolledResult: vi.fn(),
    setSelectedThreadId: vi.fn(),
    setIsOverrideOpen: vi.fn(),
    setOverrideThreadId: vi.fn(),
    setOverrideErrorMessage: vi.fn(),
    setSnoozedExpanded: vi.fn(),
    setIsDieModalOpen: vi.fn(),
    setIsSetCurrentIssueOpen: vi.fn(),
    setSelectedThread: vi.fn(),
    setIsActionSheetOpen: vi.fn(),
    setIsDirectReadOpen: vi.fn(),
    openLayer: vi.fn(),
    closeLayer: vi.fn(),
    setActiveRatingThread: vi.fn(),
    setShowMigrationDialog: vi.fn(),
    setThreadToMigrate: vi.fn(),
    setShowSimpleMigration: vi.fn(),
    setIsRatingView: vi.fn(),
    setIsShuffleOpen: vi.fn(),
    setShuffleError: vi.fn(),
    setRating: vi.fn(),
    setErrorMessage: vi.fn(),
    ...overrides,
  }
}

export const mockRateMutation = {
  mutate: vi.fn().mockResolvedValue({ rate: undefined, bootstrap: null }),
  isPending: false,
}
export const mockRefetchBootstrap = vi.fn().mockResolvedValue(undefined)

export function renderUseRollRating(
  stateOverrides: Partial<RollPageState & RollPageStateSetters> = {},
  paramsOverrides: Partial<Parameters<typeof useRollRating>[0]> = {},
) {
  const state = mockState({ activeRatingThread: ACTIVE_THREAD, ...stateOverrides })
  let controller: RollPendingSelectionController | null = null
  const { result, rerender } = renderHook(
    () => {
      controller = useRollPendingSelectionController(1)
      return useRollRating({
        state,
        rateMutation: mockRateMutation,
        refetchRollPool: mockRefetchBootstrap,
        pendingSelection: controller,
        ...paramsOverrides,
      })
    },
    { wrapper: createWrapper() },
  )
  return {
    result,
    state,
    rerender,
    getController: () => {
      if (!controller) throw new Error('pending-selection controller was not captured')
      return controller
    },
  }
}
