import type { RollResponse, SnoozeSessionResponse } from '../types'
import type { RollScopedSnapshot } from './apiTypes'
import { createNativeRollMutationApi } from './nativeRollMutationApi'
import { defaultHttpClient, type HttpClient } from './httpClient'
import { createRollApi, readRollSnoozes } from './api-roll'
import type {
  DieStateResponse,
  EligibleIssueIdsResponse,
  IssueCardsResponse,
} from './rollResourcesApi'
import type { IssueCard } from './issueCardsApi'

const RECOVERY_CONFIG = { skipAuthRedirect: true }

function snoozeResponseFromOffer(response: RollResponse): SnoozeSessionResponse {
  return {
    current_die: response.die_size,
    pending_thread_id: response.thread_id ?? null,
    reading_mode_suggested: false,
    correction: null,
  }
}

/**
 * Build the protected roll-mutation service bound to an HTTP client.
 *
 * The rating is delegated to the issue-rating writer rather than re-implemented
 * here, so one code path serves Roll completions and direct Thread-row ratings
 * and every caller gets the same retry-safe key handling.
 *
 * Recovery reads the scoped Roll resources (die-state, eligible ids, cards)
 * with redirects skipped, never an aggregate bootstrap read (#6497).
 *
 * @param client - HTTP transport used for every request.
 * @returns The protected roll-mutation service bound to `client`.
 */
export function createProtectedRollMutationApi(client: HttpClient) {
  const rollOffers = createRollApi(client)
  const { rate } = createNativeRollMutationApi(client)
  return {
    rate,
    snooze: async (expectedPendingThreadId?: number): Promise<SnoozeSessionResponse> => {
      // The Roll action-sheet snooze is the same native offer as Reroll: the
      // Rust writer records the snooze event, advances the die and selects the
      // replacement atomically. The legacy v1 snooze route is retired (#4338).
      const response = await rollOffers.reroll(expectedPendingThreadId)
      return snoozeResponseFromOffer(response)
    },
    scopedSnapshot: async (issueIds: readonly number[] = []): Promise<RollScopedSnapshot> => {
      const snoozed = readRollSnoozes()
      const [dieState, eligible] = await Promise.all([
        client.get<DieStateResponse>('/v2/roll/die-state', RECOVERY_CONFIG),
        client.get<EligibleIssueIdsResponse>(
          '/v2/roll/eligible-issue-ids',
          snoozed.length > 0
            ? { ...RECOVERY_CONFIG, params: { snoozed: snoozed.join(',') } }
            : RECOVERY_CONFIG,
        ),
      ])
      const wanted = Array.from(new Set([
        ...issueIds,
        ...(eligible.issue_ids ?? []),
      ])).filter((id) => Number.isSafeInteger(id) && id > 0)
      let cards: IssueCard[] = []
      if (wanted.length > 0) {
        const response = await client.post<IssueCardsResponse, { issue_ids: number[] }>(
          '/v2/issues/cards',
          { issue_ids: wanted },
          RECOVERY_CONFIG,
        )
        cards = response.items ?? []
      }
      return { dieState, eligible, cards }
    },
  }
}

export const protectedRollMutationApi = createProtectedRollMutationApi(defaultHttpClient())
