import type { QueryClient } from '@tanstack/react-query'
import type { DieStateResponse } from '../services/rollResourcesApi'
import type { RollResponse, RollResultView } from '../types'
import { DICE_LADDER } from '../components/diceLadder'
import { rememberIssueCover } from './coversCacheEffects'
import { markRollCommittedWrite } from './rollCacheEffects'
import { queryKeys } from './queryKeys'
import { isRollPoolCurrent } from './rollWriteThroughCacheEffects'

/*
 * Offer cache effects (#7511). A successful Roll or Roll Again offer carries
 * everything the result screen needs, so the offer writes it into the cache
 * and starts no read before the result shows. The production log showed a
 * die-state read and two issue-card reads after every offer. They are gone
 * from this path:
 * - die-state: the offer names the committed die and the newest roll event,
 *   and the ladder and reset die do not change on an offer.
 * - issue cards: an offer changes no card. A Roll Again changes the eligible
 *   ids, and that read asks only for ids it has not loaded.
 * - eligible ids: the board needs one read after the write. It runs once the
 *   result is on screen, through `refreshRollPoolAfterResult`.
 */

/** Write a successful offer's die, roll event and result view into the cache. */
export function applyRollOfferResponse(client: QueryClient, response: RollResponse): void {
  markRollCommittedWrite(client)
  if (DICE_LADDER.includes(response.die_size)) {
    // The offer response has no roll time. A Roll Again is the only offer
    // that recovers a lost response, and it never offers the series it
    // passed, so the thread alone tells a new roll event from this one.
    const lastRoll: DieStateResponse['last_roll'] = {
      die: response.die_size,
      issue_id: response.issue_id,
      issue_number: response.issue_number,
      result: response.result,
      rolled_at: null,
      thread_id: response.thread_id,
    }
    client.setQueryData<DieStateResponse>(queryKeys.roll.dieState(), (current) => ({
      die: response.die_size,
      ladder: current?.ladder ?? [...DICE_LADDER],
      default_die: current?.default_die ?? 6,
      last_roll: lastRoll,
    }))
  }
  const issueId = response.issue_id
  const view = response.result_view
  if (issueId == null || view == null) return
  client.setQueryData<RollResultView>(queryKeys.roll.resultView(issueId), view)
  rememberIssueCover(client, issueId, view.cover_url)
}

/**
 * Read the eligible pool once, after the offer's result is on screen. Every
 * committed write makes the board wait for a read fetched after it (#6029),
 * and #7492 allows one such read after the result shows.
 */
export function refreshRollPoolAfterResult(client: QueryClient): void {
  // A snoozing offer seeds the pool it committed, so no read is due (#7513).
  if (isRollPoolCurrent(client)) return
  void client.invalidateQueries({ queryKey: queryKeys.roll.eligibleIssueIdsAll() })
}
