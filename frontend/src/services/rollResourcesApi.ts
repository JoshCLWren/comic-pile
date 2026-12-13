import {
  createNativeV2Client,
  type DieStateResponse,
  type EligibleIssueIdsResponse,
  type IssueCardsResponse,
  type SwitchPrerequisiteRequest,
  type SwitchPrerequisiteResponse,
} from '../generated/nativeV2Client'
import type { components } from '../generated/openapi'
import { defaultHttpClient, type HttpClient } from './httpClient'

export type {
  DieStateResponse,
  EligibleIssueIdsResponse,
  IssueCardsResponse,
}

/** One physical face of the authoritative die plan (#6791/#6793). */
export type RollFace = components['schemas']['RollFace']
/** What landing on one physical face does. */
export type RollFaceKind = components['schemas']['RollFaceKind']
/** The ordered, typed faces of the current logical die. */
export type RollFacePlan = components['schemas']['RollFacePlan']
export type RollPrerequisiteSwitchRequest = SwitchPrerequisiteRequest['body']
export type RollPrerequisiteSwitchResponse = SwitchPrerequisiteResponse

/**
 * Build the scoped Roll resource service bound to an HTTP client.
 *
 * The generated native v2 client owns the URL, method and body contract for
 * `GET /v2/roll/die-state`, `GET /v2/roll/eligible-issue-ids`,
 * `POST /v2/issues/cards` and `POST /v2/roll/switch-prerequisite`. This adapter
 * keeps reader-facing argument shapes: browser-owned temporary snoozes as
 * thread ids, and a bounded batch of visible issue ids.
 *
 * @param client - HTTP transport used for every Roll resource request.
 * @returns The Roll resources service bound to `client`.
 */
export function createRollResourcesApi(client: HttpClient) {
  const nativeV2 = createNativeV2Client(client)

  return {
    dieState: (): Promise<DieStateResponse> => nativeV2.dieState(),
    eligibleIssueIds: (snoozedThreadIds: readonly number[] = []): Promise<EligibleIssueIdsResponse> =>
      nativeV2.eligibleIssueIds({
        query: snoozedThreadIds.length > 0 ? { snoozed: snoozedThreadIds.join(',') } : {},
      }),
    issueCards: (issueIds: readonly number[]): Promise<IssueCardsResponse> =>
      nativeV2.issueCards({ body: { issue_ids: [...issueIds] } }),
    switchPrerequisite: (
      request: RollPrerequisiteSwitchRequest,
    ): Promise<RollPrerequisiteSwitchResponse> =>
      nativeV2.switchPrerequisite({ body: request }),
  }
}

export type RollResourcesApi = ReturnType<typeof createRollResourcesApi>

export const rollResourcesApi = createRollResourcesApi(defaultHttpClient())
