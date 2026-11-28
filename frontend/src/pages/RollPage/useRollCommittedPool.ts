import { skipToken, useQuery, useQueryClient } from '@tanstack/react-query'
import { queryKeys } from '../../query/queryKeys'
import type { EligibleIssueIdsResponse } from '../../services/rollResourcesApi'
import type { IssueCard } from '../../services/issueCardsApi'
import type { RollBootstrapThread } from '../../types/rollBootstrap'

/** Whether the rendered pool is the committed pool, or why it is withheld. */
export type RollPoolStatus = 'ready' | 'updating' | 'unavailable'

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

interface UseRollCommittedPoolParams {
  /** Bootstrap `roll_pool`: server-built from the committed die and the cookie at fetch time. */
  bootstrapPool: RollBootstrapThread[]
  bootstrapIsError: boolean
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
 * neither is current the pool is withheld as `updating` (a refetch is in
 * flight) or `unavailable` (the refetches failed); it is never shown stale.
 */
export function useRollCommittedPool({
  bootstrapPool,
  bootstrapIsError,
  committedDie,
  eligible,
  cards,
  cardsPending,
}: UseRollCommittedPoolParams): RollCommittedPool {
  const queryClient = useQueryClient()
  const { data: committedWriteAt } = useQuery<number>({
    queryKey: queryKeys.roll.committedWriteAt(),
    queryFn: skipToken,
  })
  const writtenAt = committedWriteAt ?? 0
  const bootstrapUpdatedAt = queryClient.getQueryState(queryKeys.roll.bootstrap())?.dataUpdatedAt ?? 0

  const eligibleIsCurrent = eligible.data != null
    && (eligible.dataUpdatedAt ?? 0) >= writtenAt
    && eligible.data.die === committedDie
  if (eligibleIsCurrent && eligible.data) {
    const rows = new Map(bootstrapPool.map((thread) => [thread.id, thread]))
    const cardByIssueId = new Map(cards.map((card) => [card.issue_id, card]))
    const pool: RollBootstrapThread[] = []
    for (const [index, threadId] of eligible.data.thread_ids.entries()) {
      const issueId = eligible.data.issue_ids[index]
      const row = rows.get(threadId)
      if (row) {
        pool.push(row)
        continue
      }
      // The bootstrap window predates this pool: name the face from its card.
      const card = issueId == null ? undefined : cardByIssueId.get(issueId)
      if (!card) {
        return { status: cardsPending ? 'updating' : 'unavailable', pool: [] }
      }
      pool.push({
        id: threadId,
        title: card.thread_title,
        format: '',
        issue_id: card.issue_id,
        issue_number: card.issue_number,
      })
    }
    return { status: 'ready', pool }
  }

  if (bootstrapUpdatedAt >= writtenAt) {
    // The server built this window from the committed die and the snooze
    // cookie it was sent. A snooze recorded since is a committed write, which
    // makes this read older than `writtenAt` and lands in the branch below.
    return { status: 'ready', pool: bootstrapPool.slice(0, committedDie) }
  }

  const failed = (eligible.isError === true && eligible.isFetching !== true) || bootstrapIsError
  return { status: failed ? 'unavailable' : 'updating', pool: [] }
}
