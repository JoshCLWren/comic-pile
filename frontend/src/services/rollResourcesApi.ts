import type { components } from '../generated/openapi'
import { defaultHttpClient, type HttpClient } from './httpClient'
import { typedOperation } from './typedOperation'

export type DieStateResponse = components['schemas']['RollDieStateResponse']
export type EligibleIssueIdsResponse = components['schemas']['RollEligibleIssueIdsResponse']
export type IssueCardsResponse = components['schemas']['IssueCardsResponse']

/** One physical face of the authoritative die plan (#6791/#6793). */
export type RollFace = components['schemas']['RollFace']
/** What landing on one physical face does. */
export type RollFaceKind = components['schemas']['RollFaceKind']
/** The ordered, typed faces of the current logical die. */
export type RollFacePlan = components['schemas']['RollFacePlan']
export type RollPrerequisiteSwitchRequest = components['schemas']['RollPrerequisiteSwitchRequest']
export type RollPrerequisiteSwitchResponse = components['schemas']['RollPrerequisiteSwitchResponse']
/** Eligible Read Next continuation for one rated issue (#8337). */
export type RollReadNextResponse = components['schemas']['RollReadNextResponse']
export type RollReadNextDestination = components['schemas']['RollReadNextDestination']

/**
 * Build the scoped Roll resource service bound to an HTTP client.
 *
 * The Rust handlers own the Roll contract (#6758): `typedOperation` infers the
 * body, query and response of `GET /v2/roll/die-state`,
 * `GET /v2/roll/eligible-issue-ids`, `POST /v2/issues/cards` and
 * `POST /v2/roll/switch-prerequisite` from that contract. This adapter keeps
 * reader-facing argument shapes: browser-owned temporary snoozes as thread ids,
 * and a bounded batch of visible issue ids.
 *
 * @param client - HTTP transport used for every Roll resource request.
 * @returns The Roll resources service bound to `client`.
 */
export function createRollResourcesApi(client: HttpClient) {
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
      typedOperation(client, 'post', '/api/v2/issues/cards', { body: { issue_ids: [...issueIds] } }),
    switchPrerequisite: (
      request: RollPrerequisiteSwitchRequest,
    ): Promise<RollPrerequisiteSwitchResponse> =>
      typedOperation(client, 'post', '/api/v2/roll/switch-prerequisite', { body: request }),
    readNext: (ratedIssueId: number): Promise<RollReadNextResponse> =>
      typedOperation(client, 'get', '/api/v2/roll/read-next', {
        query: { rated_issue_id: ratedIssueId },
      }),
  }
}

export type RollResourcesApi = ReturnType<typeof createRollResourcesApi>

export const rollResourcesApi = createRollResourcesApi(defaultHttpClient())
