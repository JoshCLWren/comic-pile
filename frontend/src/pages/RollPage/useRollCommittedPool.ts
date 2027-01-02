import { useMemo, useRef } from 'react'
import { skipToken, useQuery } from '@tanstack/react-query'
import { queryKeys } from '../../query/queryKeys'
import type { EligibleIssueIdsResponse, RollFacePlan } from '../../services/rollResourcesApi'
import type { IssueCard } from '../../services/issueCardsApi'
import type { RollPoolThread } from '../../types/roll'

/** Whether the rendered pool is the committed pool, or why it is withheld. */
export type RollPoolStatus = 'ready' | 'updating' | 'unavailable'

/**
 * When the latest committed die write happened (0 before any write this page
 * lifetime). Reads fetched before it describe pre-write state.
 */
export function useCommittedRollWriteAt(): number {
  const { data } = useQuery<number>({
    queryKey: queryKeys.roll.committedWriteAt(),
    queryFn: skipToken,
  })
  return data ?? 0
}

/**
 * When the latest pool-preserving write happened (0 for none). Reads after a
 * plain roll may keep showing the last ready faces until they refresh; a newer
 * committed pool write makes this marker stale (#6107).
 */
export function useRollSilentRefreshAt(): number {
  const { data } = useQuery<number>({
    queryKey: queryKeys.roll.silentRefreshAt(),
    queryFn: skipToken,
  })
  return data ?? 0
}

export interface RollCommittedPool {
  status: RollPoolStatus
  /** The committed pool in queue order; empty unless `status` is `ready`. */
  pool: RollPoolThread[]
  /**
   * The last count any read named, kept while a refetch recomputes the pool so
   * a loading state can never be rendered as an empty one (#7626). Null until
   * a read has named a pool, and null again whenever the window is withheld;
   * never fabricated as zero.
   */
  knownCount: number | null
  /**
   * The ordered, typed face plan of the same current read (`face_plan`), so
   * the die can paint action faces exactly where the server planned them
   * (#6791/#6793). Null whenever the pool is withheld: a stale or failed
   * read never contributes a plan.
   */
  facePlan: RollFacePlan | null
  /**
   * Eligible, non-snoozed frontiers before the die-sized face cap. Selection
   * animation choosing needs the real pool size so a library larger than the
   * die still picks a non-die animation instead of treating it as a die pool.
   */
  eligiblePoolSize: number
}

interface EligibleRead {
  data?: EligibleIssueIdsResponse
  dataUpdatedAt?: number
  isError?: boolean
  isFetching?: boolean
}

export interface UseRollCommittedPoolParams {
  /** From `useCommittedRollWriteAt`. */
  committedWriteAt: number
  /** From `useRollSilentRefreshAt`; only this write may reuse the last faces. */
  silentRefreshAt?: number
  /** The committed logical die (seeded by every committed die write). */
  committedDie: number
  eligible: EligibleRead
  cards: readonly IssueCard[]
  cardsPending: boolean
}

/**
 * The single projection the Roll board, gallery and header count render (#6029).
 *
 * The scoped eligible ids and the bounded issue-card batch describe the
 * committed pool. After a committed die write (Roll Again, snooze, die command,
 * reset, unsnooze) either may still hold the pre-write pool, and mixing them
 * showed a window that matched neither. A read only counts when it was fetched
 * after the latest committed write and for the committed die. When it is not
 * current the pool is `updating` (a refetch is in flight) or `unavailable` (the
 * refetch failed). Only a marked pool-preserving write keeps the last committed
 * window while it refreshes, so a plain roll is silent; a snooze, die change,
 * failed refresh or moved issue never shows stale faces (#6029/#6107).
 */
export function useRollCommittedPool({
  committedWriteAt,
  silentRefreshAt = 0,
  committedDie,
  eligible,
  cards,
  cardsPending,
}: UseRollCommittedPoolParams): RollCommittedPool {
  const eligibleData = eligible.data
  const eligibleUpdatedAt = eligible.dataUpdatedAt
  const eligibleIsError = eligible.isError
  const eligibleIsFetching = eligible.isFetching
  // The last ready window is the silent refresh snapshot (#6107). A committed
  // write makes the reads stale until they refetch, but a plain roll leaves the
  // pool unchanged: holding its faces avoids replacing the board with a status
  // screen. The marker is only published by that write, so a snooze, die step or
  // reset cannot show faces the committed state no longer maps (#6029).
  const lastReady = useRef<{
    die: number
    pool: RollPoolThread[]
    facePlan: RollFacePlan | null
    eligiblePoolSize: number
  } | null>(null)
  const silentRefresh = silentRefreshAt > 0 && silentRefreshAt >= committedWriteAt
  // Callers rebuild their wrapper objects (and sometimes the empty card
  // fallback array) on every render. Depending on the stable source values
  // keeps the pool's identity until a read actually changes: the die's
  // face-art projection and Dice3D's mesh are keyed on that identity (#6086).
  return useMemo<RollCommittedPool>(() => {
    const eligibleIsCurrent = eligibleData != null
      && (eligibleUpdatedAt ?? 0) >= committedWriteAt
      && eligibleData.die === committedDie
    if (eligibleIsCurrent && eligibleData) {
      const cardByIssueId = new Map(cards.map((card) => [card.issue_id, card]))
      const pool: RollPoolThread[] = []
      for (const [index, threadId] of eligibleData.thread_ids.entries()) {
        const issueId = eligibleData.issue_ids[index]
        const card = issueId == null ? undefined : cardByIssueId.get(issueId)
        // The face is the (series, issue) pair, so a card is authoritative only
        // for the exact eligible issue. A missing card withholds the window
        // instead of half-rendering a stale identity.
        if (!card) {
          return {
            status: cardsPending ? 'updating' : 'unavailable',
            pool: [],
            // The eligible read already named the pool size while only the
            // faces are loading; a completed card read that still cannot name
            // the moved issue withholds the count with the window (#6029).
            knownCount: cardsPending ? eligibleData.thread_ids.length : null,
            facePlan: null,
            eligiblePoolSize: eligibleData.eligible_pool_size ?? 0,
          }
        }
        pool.push({
          id: threadId,
          title: card.thread_title,
          issue_id: card.issue_id,
          issue_number: card.issue_number,
        })
      }
      const facePlan = eligibleData.face_plan ?? null
      const eligiblePoolSize = eligibleData.eligible_pool_size ?? pool.length
      lastReady.current = { die: committedDie, pool, facePlan, eligiblePoolSize }
      return { status: 'ready', pool, knownCount: pool.length, facePlan, eligiblePoolSize }
    }

    const failed = eligibleIsError === true && eligibleIsFetching !== true
    if (failed) {
      return {
        status: 'unavailable',
        pool: [],
        knownCount: null,
        facePlan: null,
        eligiblePoolSize: 0,
      }
    }
    const snapshot = lastReady.current
    return {
      status: 'updating',
      pool: silentRefresh && snapshot?.die === committedDie ? snapshot.pool : [],
      // Unknown is not zero (#7626): while the read is recomputed, keep the
      // last count it named (or the last ready window) and let the surface
      // mark it as updating. Only a real ready read may report zero.
      knownCount: eligibleData?.thread_ids.length ?? snapshot?.pool.length ?? null,
      facePlan: silentRefresh && snapshot?.die === committedDie ? snapshot.facePlan : null,
      eligiblePoolSize: silentRefresh && snapshot?.die === committedDie
        ? snapshot.eligiblePoolSize
        : (eligibleData?.eligible_pool_size ?? 0),
    }
  }, [
    committedWriteAt,
    silentRefresh,
    committedDie,
    eligibleData,
    eligibleUpdatedAt,
    eligibleIsError,
    eligibleIsFetching,
    cards,
    cardsPending,
  ])
}
