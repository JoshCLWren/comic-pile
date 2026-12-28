import type { NavigateFunction } from 'react-router-dom'
import type { DiceFaceArt } from '../../components/diceTypes'
import type { RollPendingSelectionController } from '../../state/rollPendingSelection'
import type { ThreadMetadata } from './types'
import type { RollPageState, RollPageStateSetters } from './useRollPageState'
import type { RollMutations } from './useRollThreadActions'
import type {
  SelectionAnimationPreference,
  SelectionAnimationUnlockContext,
} from './selectionAnimations'

/** Everything the page hands to `useRollActions`. */
export interface UseRollActionsParams {
  state: RollPageState & RollPageStateSetters
  /**
   * Browser-owned pending selection (#6493). The die tap reopens it instead
   * of rolling again, the snooze guard reads its thread, and a successful
   * offer seeds it.
   */
  pendingSelection?: RollPendingSelectionController | null
  navigate: NavigateFunction
  mutations: RollMutations
  refetchRollPool: () => Promise<void>
  enterRatingView: (
    threadId: number | null,
    result?: number | null,
    metadata?: ThreadMetadata | null,
  ) => Promise<void>
  /** The sheet has closed; the page offers a refresh-only retry. */
  onSnoozeRefreshFailed?: (refreshError: unknown) => void
  onSeriesSnoozed?: (threadId: number, comic: string) => void
  /** Read the exact displayed mapping at command time, or when a loading pool first becomes available. */
  getFaceArt?: () => readonly DiceFaceArt[] | null
  getDieSides?: () => number
  /** Eligible pool count for selection-animation choice. Defaults to `getDieSides()`. */
  getPoolSize?: () => number
  /** User preference for non-die selection animations (default: auto). */
  getSelectionAnimationPreference?: () => SelectionAnimationPreference
  /** Unlock history; null means history unavailable (safe fallback). */
  getSelectionAnimationUnlock?: () => SelectionAnimationUnlockContext | null
  reducedMotion?: boolean
}
