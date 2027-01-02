/**
 * #6029 review P1: a Roll face is the (series, issue) pair the committed pool
 * names, and its identity comes from the scoped card projection.
 */
import { renderHook } from '../test/renderWithQueryClient'
import { describe, expect, it } from 'vitest'
import { useRollCommittedPool, type UseRollCommittedPoolParams } from '../pages/RollPage/useRollCommittedPool'
import type { IssueCard } from '../services/issueCardsApi'
import type { EligibleIssueIdsResponse } from '../services/rollResourcesApi'
import { cast } from '../utils/cast'

const WRITTEN_AT = 1_000

function eligibleResponse(
  die: number,
  threadIds: number[],
  issueIds: number[],
  eligiblePoolSize = threadIds.length,
): EligibleIssueIdsResponse {
  const faces: EligibleIssueIdsResponse['face_plan']['faces'] = threadIds.map((threadId, index) => ({
    number: index + 1,
    kind: 'comic' as const,
    thread_id: threadId,
    issue_id: issueIds[index],
  }))
  if (threadIds.length >= 2) {
    for (let number = threadIds.length + 1; number <= die; number += 1) faces.push({ number, kind: 'roll_again' })
  }
  return {
    die,
    issue_ids: issueIds,
    thread_ids: threadIds,
    eligible_pool_size: eligiblePoolSize,
    pool_reason: 'ready',
    graph_status: 'ok',
    face_plan: {
      die,
      comic_count: threadIds.length,
      requires_roll: threadIds.length >= 2,
      resolving_faces: threadIds.map((_, index) => index + 1),
      faces,
    },
  }
}

function project(options: {
  issueIds: number[]
  threadIds: number[]
  cards?: IssueCard[]
  cardsPending?: boolean
  eligiblePoolSize?: number
}) {
  return renderHook(() =>
    useRollCommittedPool({
      committedWriteAt: WRITTEN_AT,
      committedDie: 6,
      eligible: {
        data: eligibleResponse(6, options.threadIds, options.issueIds, options.eligiblePoolSize),
        dataUpdatedAt: WRITTEN_AT + 5,
        isError: false,
        isFetching: false,
      },
      cards: options.cards ?? [],
      cardsPending: options.cardsPending ?? false,
    }),
  ).result.current
}

// SAFETY: the projection reads only issue_id, thread_title and issue_number.
const card200 = cast<IssueCard>({ issue_id: 200, thread_id: 2, thread_title: 'X-Men', issue_number: '1' })
const card201 = cast<IssueCard>({ issue_id: 201, thread_id: 2, thread_title: 'X-Men', issue_number: '2' })

describe('useRollCommittedPool face identity (#6029)', () => {
  it('names each face from its exact card and passes the face plan through (#6793)', () => {
    const projected = project({ issueIds: [200], threadIds: [2], cards: [card200] })
    expect(projected).toEqual({
      status: 'ready',
      pool: [{ id: 2, title: 'X-Men', issue_id: 200, issue_number: '1' }],
      knownCount: 1,
      facePlan: eligibleResponse(6, [2], [200]).face_plan,
      eligiblePoolSize: 1,
    })
  })

  it('preserves the unbounded eligible pool size when the die caps the face list', () => {
    const cards = [2, 3, 4, 5, 6, 7].map((threadId, index) =>
      cast<IssueCard>({
        issue_id: 200 + index,
        thread_id: threadId,
        thread_title: `Series ${threadId}`,
        issue_number: '1',
      }),
    )
    const projected = project({
      issueIds: [200, 201, 202, 203, 204, 205],
      threadIds: [2, 3, 4, 5, 6, 7],
      cards,
      eligiblePoolSize: 31,
    })

    expect(projected.pool).toHaveLength(6)
    expect(projected.eligiblePoolSize).toBe(31)
  })

  it('takes the current issue from its card when the series moved to another issue', () => {
    const moved = project({ issueIds: [201], threadIds: [2], cards: [card201] })

    expect(moved.status).toBe('ready')
    expect(moved.pool).toEqual([
      { id: 2, title: 'X-Men', issue_id: 201, issue_number: '2' },
    ])
  })

  it('withholds the face and the plan until the moved issue can be named', () => {
    expect(project({ issueIds: [201], threadIds: [2], cardsPending: true })).toEqual({
      status: 'updating',
      pool: [],
      // The eligible read named two comics; only their faces are loading.
      knownCount: 1,
      facePlan: null,
      eligiblePoolSize: 1,
    })
    expect(project({ issueIds: [201], threadIds: [2], cardsPending: false })).toEqual({
      status: 'unavailable',
      pool: [],
      knownCount: null,
      facePlan: null,
      eligiblePoolSize: 1,
    })
  })

  it('keeps the committed pool identity stable until a source read changes (#6086)', () => {
    // RollPage memoizes the cards; the eligible wrapper itself is rebuilt on
    // every render. The projection must not follow it.
    let eligibleData: EligibleIssueIdsResponse = eligibleResponse(6, [2], [200])
    const eligible = {
      data: eligibleData,
      dataUpdatedAt: WRITTEN_AT + 5,
      isError: false,
      isFetching: false,
    }
    const cards: IssueCard[] = [card200]
    const { result, rerender } = renderHook(() =>
      useRollCommittedPool({
        committedWriteAt: WRITTEN_AT,
        committedDie: 6,
        eligible,
        cards,
        cardsPending: false,
      }),
    )
    const firstPool = result.current.pool
    rerender()
    expect(result.current.pool).toBe(firstPool)

    eligibleData = eligibleResponse(6, [2], [201])
    eligible.data = eligibleData
    rerender()
    expect(result.current.status).toBe('unavailable')
    expect(result.current.pool).not.toBe(firstPool)
  })
})

describe('useRollCommittedPool silent refresh (#6107)', () => {
  const ready: UseRollCommittedPoolParams = {
    committedWriteAt: WRITTEN_AT,
    committedDie: 6,
    eligible: {
      data: eligibleResponse(6, [2], [200]),
      dataUpdatedAt: WRITTEN_AT + 5,
      isError: false,
      isFetching: false,
    },
    cards: [card200],
    cardsPending: false,
  }

  it('holds the last committed faces during a read refresh for the same die', () => {
    const { result, rerender } = renderHook(
      (params: UseRollCommittedPoolParams) => useRollCommittedPool(params),
      { initialProps: ready },
    )
    expect(result.current.status).toBe('ready')
    const committedFaces = result.current.pool

    rerender({
      ...ready,
      committedWriteAt: WRITTEN_AT + 1_000,
      silentRefreshAt: WRITTEN_AT + 1_000,
    })

    expect(result.current.status).toBe('updating')
    expect(result.current.pool).toBe(committedFaces)
    // The silent-refresh snapshot carries the same face plan (#6793).
    expect(result.current.facePlan).toEqual(ready.eligible.data?.face_plan ?? null)
  })

  it('drops the snapshot for a pool-changing write at the same die', () => {
    const { result, rerender } = renderHook(
      (params: UseRollCommittedPoolParams) => useRollCommittedPool(params),
      { initialProps: ready },
    )
    expect(result.current.status).toBe('ready')

    // A snoozing roll leaves the marker on the older write, even though the die
    // did not change: the passed series is no longer in the committed pool.
    rerender({ ...ready, committedWriteAt: WRITTEN_AT + 1_000 })

    expect(result.current.status).toBe('updating')
    expect(result.current.pool).toEqual([])
  })

  it('drops the snapshot when the committed die changed', () => {
    const { result, rerender } = renderHook(
      (params: UseRollCommittedPoolParams) => useRollCommittedPool(params),
      { initialProps: ready },
    )
    expect(result.current.status).toBe('ready')

    rerender({ ...ready, committedWriteAt: WRITTEN_AT + 1_000, committedDie: 8 })

    expect(result.current.status).toBe('updating')
    expect(result.current.pool).toEqual([])
  })

  it('never presents the snapshot as current when the refresh failed', () => {
    const { result, rerender } = renderHook(
      (params: UseRollCommittedPoolParams) => useRollCommittedPool(params),
      { initialProps: ready },
    )
    expect(result.current.status).toBe('ready')

    rerender({
      ...ready,
      committedWriteAt: WRITTEN_AT + 1_000,
      eligible: { ...ready.eligible, isError: true },
    })

    expect(result.current.status).toBe('unavailable')
    expect(result.current.pool).toEqual([])
  })
})
