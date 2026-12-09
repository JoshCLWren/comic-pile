import type {
  RatePayload,
  RateResponsePayload,
  RollResponse,
  SnoozeSessionResponse,
} from '../types'
import type {
  RollPrerequisiteSwitchRequest,
  RollPrerequisiteSwitchResponse,
} from '../types/rollPool'
import type {
  DieStateResponse,
  EligibleIssueIdsResponse,
} from './rollResourcesApi'
import type { IssueCard } from './issueCardsApi'

/**
 * One scoped Roll recovery snapshot (#6497): the die-state, eligible ids and
 * the visible cards a protected mutation reconciles against after a
 * 401/403/503 or an ambiguous network failure. There is no aggregate read.
 */
export interface RollScopedSnapshot {
  dieState: DieStateResponse
  eligible: EligibleIssueIdsResponse
  cards: IssueCard[]
}

/**
 * Native unsnooze response; `restored` is false when only the snooze was removed.
 * It carries no snooze count: temporary snoozes are browser-owned.
 */
export type RollUnsnoozeResponse = Omit<RollResponse, 'snoozed_count'> & { restored: boolean }

export interface RollApi {
  roll: (expectedPendingThreadId?: number) => Promise<RollResponse>
  dismissPending: () => Promise<void>
  switchPrerequisite: (request: RollPrerequisiteSwitchRequest) => Promise<RollPrerequisiteSwitchResponse>
  reroll: (expectedPendingThreadId?: number) => Promise<RollResponse>
  unsnooze: (threadId: number) => Promise<RollUnsnoozeResponse>
  setDie: (die: number) => Promise<void>
  reset: () => Promise<{ die: number; replayed: boolean }>
}

export interface ProtectedRollMutationApi {
  rate: (data: RatePayload) => Promise<RateResponsePayload>
  snooze: (expectedPendingThreadId?: number) => Promise<SnoozeSessionResponse>
  /** Scoped recovery read used after auth/ambiguous failures (#6497). */
  scopedSnapshot: (issueIds?: readonly number[]) => Promise<RollScopedSnapshot>
}

export type SessionApi = ReturnType<typeof import('./api-sessions').createSessionApi>

export interface CacheEffectsApi {
  applyRatedThreadCache: (
    client: import('@tanstack/react-query').QueryClient,
    thread: RateResponsePayload,
    options?: { refetchRollResources?: boolean },
  ) => Promise<void>
  applyCommittedRollDie?: (
    client: import('@tanstack/react-query').QueryClient,
    die: number,
  ) => void
  invalidateRollResourcesAfterSnooze: (client: import('@tanstack/react-query').QueryClient) => Promise<void>
}

/** Injectable dependencies for the Roll mutation hooks (snooze/rate). */
export interface RollMutationDeps {
  protectedApi?: ProtectedRollMutationApi
  cacheEffects?: CacheEffectsApi
}

/** The subset of `dependenciesApi` used by the Roll page's batch blocker load. */
export interface RollDependenciesApi {
  getBatchBlockingInfo: (threadIds: number[]) => Promise<import('../types').BatchBlockingInfoResponse>
}
