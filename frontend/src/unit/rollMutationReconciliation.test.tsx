import { beforeEach, describe, expect, it, vi } from 'vitest'
import { QueryClient } from '@tanstack/react-query'
import {
  isAmbiguousNetworkFailure,
  reconcileAmbiguousRollMutation,
  reconcileAmbiguousRollOffer,
  refreshRollScopedState,
} from '../hooks/rollMutationReconciliation'
import { readRollSnoozes } from '../services/api-roll'
import { queryKeys } from '../query/queryKeys'
import type { ProtectedRollMutationApi, RollScopedSnapshot } from '../services/apiTypes'

function snapshot(lastRollThreadId: number | null): RollScopedSnapshot {
  return {
    dieState: {
      die: 6,
      ladder: [2, 4, 6, 8, 10, 12, 20],
      default_die: 6,
      last_roll: lastRollThreadId == null
        ? null
        : {
            thread_id: lastRollThreadId,
            issue_id: 100,
            issue_number: '1',
            result: 3,
            die: 6,
            rolled_at: '2026-01-01T00:00:00.000Z',
          },
    },
    eligible: { die: 6, issue_ids: [], thread_ids: [], pool_reason: 'ready' },
    cards: [],
  }
}

function makeApi(): ProtectedRollMutationApi {
  return { rate: vi.fn(), snooze: vi.fn(), scopedSnapshot: vi.fn() }
}

const api = makeApi()
const mockedSnapshot = vi.mocked(api.scopedSnapshot)

beforeEach(() => {
  mockedSnapshot.mockReset()
  localStorage.clear()
  globalThis.document.cookie = 'comicpile_roll_snoozes=; expires=Thu, 01 Jan 1970 00:00:00 GMT; path=/'
})

describe('Roll mutation reconciliation', () => {
  it('classifies only response-less timeout and network failures as ambiguous', () => {
    expect(isAmbiguousNetworkFailure(null)).toBe(false)
    expect(isAmbiguousNetworkFailure('timeout')).toBe(false)
    expect(isAmbiguousNetworkFailure({ response: { status: 500 }, code: 'ECONNABORTED' })).toBe(false)
    expect(isAmbiguousNetworkFailure({ code: 'ECONNABORTED' })).toBe(true)
    expect(isAmbiguousNetworkFailure({ code: 'ETIMEDOUT' })).toBe(true)
    expect(isAmbiguousNetworkFailure(new Error('request timeout'))).toBe(true)
    expect(isAmbiguousNetworkFailure(new Error('Network Error'))).toBe(true)
    expect(isAmbiguousNetworkFailure(new Error('ordinary failure'))).toBe(false)
  })

  it('proves a snooze committed when the last roll names the replacement thread', async () => {
    mockedSnapshot.mockResolvedValue(snapshot(9))

    await expect(reconcileAmbiguousRollMutation(7, null, api)).resolves.toMatchObject({ committed: true })
    expect(mockedSnapshot).toHaveBeenCalledTimes(1)
  })

  it('does not prove a snooze when the passed series is still the last roll', async () => {
    mockedSnapshot.mockResolvedValue(snapshot(7))

    await expect(reconcileAmbiguousRollMutation(7, null, api)).resolves.toMatchObject({ committed: false })
  })

  it('proves a rating committed from the rated issue card alone', async () => {
    const readSnapshot = snapshot(7)
    readSnapshot.cards = [
      // SAFETY: only the fields the proof reads are exercised here.
      { issue_id: 100, status: 'read', rating: 4 } as RollScopedSnapshot['cards'][number],
    ]
    mockedSnapshot.mockResolvedValue(readSnapshot)

    await expect(reconcileAmbiguousRollMutation(7, 100, api)).resolves.toMatchObject({ committed: true })
    expect(mockedSnapshot).toHaveBeenCalledWith([100])
  })

  it('does not prove a rating when the card is still unread', async () => {
    const unreadSnapshot = snapshot(7)
    unreadSnapshot.cards = [
      // SAFETY: only the fields the proof reads are exercised here.
      { issue_id: 100, status: 'unread', rating: null } as RollScopedSnapshot['cards'][number],
    ]
    mockedSnapshot.mockResolvedValue(unreadSnapshot)

    await expect(reconcileAmbiguousRollMutation(7, 100, api)).resolves.toMatchObject({ committed: false })
  })

  it('records the passed snooze before refreshing after a committed replacement', async () => {
    const onCommitted = vi.fn()
    mockedSnapshot.mockResolvedValue(snapshot(9))

    const recovered = await reconcileAmbiguousRollOffer(7, api, onCommitted)

    expect(recovered.committed).toBe(true)
    expect(onCommitted).toHaveBeenCalledTimes(1)
    expect(readRollSnoozes()).toEqual([7])
    expect(mockedSnapshot).toHaveBeenCalledTimes(2)
  })

  it('does not invent a snooze when the passed series is still pending', async () => {
    const onCommitted = vi.fn()
    mockedSnapshot.mockResolvedValue(snapshot(7))

    const recovered = await reconcileAmbiguousRollOffer(7, api, onCommitted)

    expect(recovered.committed).toBe(false)
    expect(onCommitted).not.toHaveBeenCalled()
    expect(readRollSnoozes()).toEqual([])
    expect(mockedSnapshot).toHaveBeenCalledTimes(1)
  })

  it('refreshes only the scoped Roll resources', async () => {
    const client = new QueryClient()
    const invalidate = vi.spyOn(client, 'invalidateQueries').mockResolvedValue(undefined)

    await refreshRollScopedState(client)

    expect(invalidate).toHaveBeenCalledWith({ queryKey: queryKeys.roll.dieState(), exact: true })
    expect(invalidate).toHaveBeenCalledWith({ queryKey: queryKeys.roll.eligibleIssueIdsAll() })
    expect(invalidate).toHaveBeenCalledWith({ queryKey: queryKeys.roll.issueCardsAll() })
    expect(invalidate).toHaveBeenCalledTimes(3)
  })
})
