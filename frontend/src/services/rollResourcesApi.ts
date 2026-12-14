import {
  createNativeV2Client,
  type IssueCardsResponse,
} from '../generated/nativeV2Client'
import type { components } from '../generated/openapi'
import { defaultHttpClient, type HttpClient } from './httpClient'
import { typedOperation } from './typedOperation'

export type DieStateResponse = components['schemas']['RollDieStateResponse']
export type EligibleIssueIdsResponse = components['schemas']['RollEligibleIssueIdsResponse']
export type { IssueCardsResponse }

/** One physical face of the authoritative die plan (#6791/#6793). */
export type RollFace = components['schemas']['RollFace']
/** What landing on one physical face does. */
export type RollFaceKind = components['schemas']['RollFaceKind']
/** The ordered, typed faces of the current logical die. */
export type RollFacePlan = components['schemas']['RollFacePlan']
export type RollPrerequisiteSwitchRequest = components['schemas']['RollPrerequisiteSwitchRequest']
export type RollPrerequisiteSwitchResponse = components['schemas']['RollPrerequisiteSwitchResponse']

/**
 * Build the scoped Roll resource service bound to an HTTP client.
 *
 * The Rust handlers own the Roll contract (#6758): `typedOperation` infers the
 * body, query and response of `GET /v2/roll/die-state`,
 * `GET /v2/roll/eligible-issue-ids` and `POST /v2/roll/switch-prerequisite`
 * from that contract. `POST /v2/issues/cards` belongs to the issue contract
 * and still uses the generated client. This adapter keeps reader-facing
 * argument shapes: browser-owned temporary snoozes as thread ids, and a
 * bounded batch of visible issue ids.
 *
 * @param client - HTTP transport used for every Roll resource request.
 * @returns The Roll resources service bound to `client`.
 */
export function createRollResourcesApi(client: HttpClient) {
  const nativeV2 = createNativeV2Client(client)

  return {
    dieState: (): Promise<DieStateResponse> =>
      typedOperation(client, 'get', '/api/v2/roll/die-state', {}),
    eligibleIssueIds: (snoozedThreadIds: readonly number[] = []): Promise<EligibleIssueIdsResponse> =>
      typedOperation(
        client,
        'get',
        '/api/v2/roll/eligible-issue-ids',
        snoozedThreadIds.length > 0 ? { query: { snoozed: snoozedThreadIds.join(',') } } : {},
      ),
    issueCards: (issueIds: readonly number[]): Promise<IssueCardsResponse> =>
      nativeV2.issueCards({ body: { issue_ids: [...issueIds] } }),
    switchPrerequisite: (
      request: RollPrerequisiteSwitchRequest,
    ): Promise<RollPrerequisiteSwitchResponse> =>
      typedOperation(client, 'post', '/api/v2/roll/switch-prerequisite', { body: request }),
  }
}

export type RollResourcesApi = ReturnType<typeof createRollResourcesApi>

export const rollResourcesApi = createRollResourcesApi(defaultHttpClient())
