import type {
  RatePayload,
  RateResponsePayload,
  RollResponse,
  SnoozeSessionResponse,
} from '../types'
import type { RollBootstrapResponse } from '../types/rollBootstrap'

/**
 * Native unsnooze response; `restored` is false when only the snooze was removed.
 * It carries no snooze count: temporary snoozes are browser-owned.
 */
export type RollUnsnoozeResponse = Omit<RollResponse, 'snoozed_count'> & { restored: boolean }

export interface RollApi {
  roll: (expectedPendingThreadId?: number) => Promise<RollResponse>
  dismissPending: () => Promise<void>
  reroll: (expectedPendingThreadId?: number) => Promise<RollResponse>
  unsnooze: (threadId: number) => Promise<RollUnsnoozeResponse>
  setDie: (die: number) => Promise<void>
  reset: () => Promise<{ die: number; replayed: boolean }>
}

export interface ProtectedRollMutationApi {
  rate: (data: RatePayload) => Promise<RateResponsePayload>
  snooze: (expectedPendingThreadId?: number) => Promise<SnoozeSessionResponse>
  bootstrap: () => Promise<RollBootstrapResponse>
}

export interface RollBootstrapApi {
  get: (timezone?: string) => Promise<RollBootstrapResponse>
  switchPrerequisite: (request: import('../types/rollBootstrap').RollPrerequisiteSwitchRequest) => Promise<import('../types/rollBootstrap').RollPrerequisiteSwitchResponse>
}

export type SessionApi = ReturnType<typeof import('./api-sessions').createSessionApi>

export interface CacheEffectsApi {
  applyRatedThreadCache: (
    client: import('@tanstack/react-query').QueryClient,
    thread: RateResponsePayload,
    options?: { refetchRollBootstrap?: boolean },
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
  bootstrapApi?: RollBootstrapApi
  cacheEffects?: CacheEffectsApi
}

/** The subset of `dependenciesApi` used by the Roll page's batch blocker load. */
export interface RollDependenciesApi {
  getBatchBlockingInfo: (threadIds: number[]) => Promise<import('../types').BatchBlockingInfoResponse>
}
