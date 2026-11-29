import { useMemo, useRef } from 'react'
import { skipToken, useQuery, useQueryClient } from '@tanstack/react-query'
import { queryKeys } from '../../query/queryKeys'
import type { EligibleIssueIdsResponse } from '../../services/rollResourcesApi'
import type { IssueCard } from '../../services/issueCardsApi'
import type { RollBootstrapThread } from '../../types/rollBootstrap'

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

/** Whether the cached bootstrap was fetched after the latest committed write. */
export function useIsRollBootstrapCurrent(committedWriteAt: number): boolean {
  const queryClient = useQueryClient()
  return (queryClient.getQueryState(queryKeys.roll.bootstrap())?.dataUpdatedAt ?? 0) >= committedWriteAt
}

export interface RollCommittedPool {
  status: RollPoolStatus
  /** The committed pool in queue order; empty unless `status` is `ready`. */
  pool: RollBootstrapThread[]
}

interface EligibleRead {
  data?: EligibleIssueIdsResponse
  dataUpdatedAt?: number
  isError?: boolean
  isFetching?: boolean
}

export interface UseRollCommittedPoolParams {
  /** Bootstrap `roll_pool`: server-built from the committed die and the cookie at fetch time. */
  bootstrapPool: RollBootstrapThread[]
  bootstrapIsError: boolean
  /** From `useIsRollBootstrapCurrent`: the bootstrap postdates the latest write. */
  bootstrapIsCurrent: boolean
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
 * Two server reads describe the committed pool: the scoped eligible ids and the
 * bootstrap `roll_pool`. After a committed die write (Roll Again, snooze, die
 * command, reset, unsnooze) either may still hold the pre-write pool, and
 * mixing them showed a window that matched neither. A read only counts when it
 * was fetched after the latest committed write (and, for the eligible ids, for
 * the committed die): the eligible ids first, else the bootstrap window. When
 * neither is current the pool is `updating` (a refetch is in flight) or
 * `unavailable` (the refetches failed). Only a marked pool-preserving write
 * keeps the last committed window while it refreshes, so a plain roll is silent;
 * a snooze, die change, failed refresh or moved issue never shows stale faces
 * (#6029/#6107).
 */
export function useRollCommittedPool({
  bootstrapPool,
  bootstrapIsError,
  bootstrapIsCurrent,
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
  // write makes both reads stale until they refetch, but a plain roll leaves the
  // pool unchanged: holding its faces avoids replacing the board with a status
  // screen. The marker is only published by that write, so a snooze, die step or
  // reset cannot show faces the committed state no longer maps (#6029).
  const lastReady = useRef<{ die: number; pool: RollBootstrapThread[] } | null>(null)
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
      const rows = new Map(bootstrapPool.map((thread) => [thread.id, thread]))
      const cardByIssueId = new Map(cards.map((card) => [card.issue_id, card]))
      const pool: RollBootstrapThread[] = []
      for (const [index, threadId] of eligibleData.thread_ids.entries()) {
        const issueId = eligibleData.issue_ids[index]
        const row = rows.get(threadId)
        // The face is the (series, issue) pair. A bootstrap row is reused only
        // for the same issue: after a rating, undo or issue correction the same
        // series can be on a different frontier, and the stale row's issue would
        // drive the cover lookup and the action sheet.
        if (row && issueId != null && row.issue_id === issueId) {
          pool.push(row)
          continue
        }
        const card = issueId == null ? undefined : cardByIssueId.get(issueId)
        if (!card) {
          return { status: cardsPending ? 'updating' : 'unavailable', pool: [] }
        }
        pool.push(row
          ? {
              // Series-level metadata stays; issue-level identity and routes do not.
              id: threadId,
              title: row.title,
              format: row.format,
              tags: row.tags,
              last_activity_at: row.last_activity_at,
              issue_id: card.issue_id,
              issue_number: card.issue_number,
            }
          : {
              id: threadId,
              title: card.thread_title,
              format: '',
              issue_id: card.issue_id,
              issue_number: card.issue_number,
            })
      }
      lastReady.current = { die: committedDie, pool }
      return { status: 'ready', pool }
    }

    if (bootstrapIsCurrent) {
      // The server built this window from the committed die and the snooze
      // cookie it was sent. A snooze recorded since is a committed write, which
      // makes this read older than `writtenAt` and lands in the branch below.
      const pool = bootstrapPool.slice(0, committedDie)
      lastReady.current = { die: committedDie, pool }
      return { status: 'ready', pool }
    }

    const failed = (eligibleIsError === true && eligibleIsFetching !== true) || bootstrapIsError
    if (failed) return { status: 'unavailable', pool: [] }
    const snapshot = lastReady.current
    return {
      status: 'updating',
      pool: silentRefresh && snapshot?.die === committedDie ? snapshot.pool : [],
    }
  }, [
    bootstrapPool,
    bootstrapIsError,
    bootstrapIsCurrent,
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
