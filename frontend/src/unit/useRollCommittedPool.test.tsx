/**
 * #6029 review P1: a Roll face is the (series, issue) pair the committed pool
 * names, never a bootstrap row matched by series alone.
 */
import { renderHook } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import { useRollCommittedPool } from '../pages/RollPage/useRollCommittedPool'
import type { IssueCard } from '../services/issueCardsApi'
import type { Tag } from '../services/api-tags'
import type { RollBootstrapThread } from '../types/rollBootstrap'
import { cast } from '../utils/cast'

const WRITTEN_AT = 1_000

function project(options: {
  bootstrapPool: RollBootstrapThread[]
  issueIds: number[]
  threadIds: number[]
  cards?: IssueCard[]
  cardsPending?: boolean
}) {
  return renderHook(() =>
    useRollCommittedPool({
      bootstrapPool: options.bootstrapPool,
      bootstrapIsError: false,
      // The bootstrap predates the latest write, so only the eligible read counts.
      bootstrapIsCurrent: false,
      committedWriteAt: WRITTEN_AT,
      committedDie: 6,
      eligible: {
        data: { die: 6, issue_ids: options.issueIds, thread_ids: options.threadIds, pool_reason: 'ready' },
        dataUpdatedAt: WRITTEN_AT + 5,
        isError: false,
        isFetching: false,
      },
      cards: options.cards ?? [],
      cardsPending: options.cardsPending ?? false,
    }),
  ).result.current
}

// The series' frontier moved from issue 200 to 201 (a rating, undo or issue
// correction), but the cached bootstrap still names issue 200.
// SAFETY: the projection only carries tags through; their fields are not read.
const mutants = cast<Tag>({ id: 7, name: 'mutants' })
const staleRow: RollBootstrapThread = {
  id: 2,
  title: 'X-Men',
  format: 'Comic',
  issue_id: 200,
  issue_number: '1',
  route_labels: ['Inferno'],
  tags: [mutants],
}
// SAFETY: the projection reads only issue_id, thread_title and issue_number.
const card201 = cast<IssueCard>({ issue_id: 201, thread_id: 2, thread_title: 'X-Men', issue_number: '2' })

describe('useRollCommittedPool face identity (#6029)', () => {
  it('reuses a bootstrap row only for the same issue', () => {
    const sameIssue = project({ bootstrapPool: [staleRow], issueIds: [200], threadIds: [2] })
    expect(sameIssue).toEqual({ status: 'ready', pool: [staleRow] })
  })

  it('takes the current issue from its card when the series moved to another issue', () => {
    const moved = project({ bootstrapPool: [staleRow], issueIds: [201], threadIds: [2], cards: [card201] })

    expect(moved.status).toBe('ready')
    expect(moved.pool).toEqual([
      {
        id: 2,
        title: 'X-Men',
        format: 'Comic',
        tags: [mutants],
        last_activity_at: undefined,
        issue_id: 201,
        issue_number: '2',
      },
    ])
    // The stale issue's routes never follow the series onto another issue.
    expect(moved.pool[0]).not.toHaveProperty('route_labels')
  })

  it('withholds the face until the moved issue can be named', () => {
    expect(
      project({ bootstrapPool: [staleRow], issueIds: [201], threadIds: [2], cardsPending: true }),
    ).toEqual({ status: 'updating', pool: [] })
    expect(
      project({ bootstrapPool: [staleRow], issueIds: [201], threadIds: [2], cardsPending: false }),
    ).toEqual({ status: 'unavailable', pool: [] })
  })
})
