import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  isAuthenticationMutationFailure,
  recoverProtectedRollMutation,
} from '../hooks/rollMutationReconciliation'
import type { ProtectedRollMutationApi, RollScopedSnapshot } from '../services/apiTypes'

function makeProtectedApi(): ProtectedRollMutationApi {
  return { rate: vi.fn(), snooze: vi.fn(), scopedSnapshot: vi.fn() }
}

const protectedRollMutationApi = makeProtectedApi()
const mockedProtectedApi = vi.mocked(protectedRollMutationApi)

function snapshot(lastRollThreadId: number | null, cards: RollScopedSnapshot['cards'] = []): RollScopedSnapshot {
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
    cards,
  }
}

const authFailure = {
  response: { status: 403, data: { detail: 'Not authenticated' } },
}

describe('protected Roll mutation recovery', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('recognizes only authentication-shaped mutation failures', () => {
    expect(isAuthenticationMutationFailure({ response: { status: 401 } })).toBe(true)
    expect(isAuthenticationMutationFailure(authFailure)).toBe(true)
    expect(isAuthenticationMutationFailure({ response: { status: 403, data: { detail: 'Forbidden' } } })).toBe(false)
    expect(isAuthenticationMutationFailure({ response: { status: 500 } })).toBe(false)
  })

  it('waits through recoverable auth failures then retries the same pending mutation once', async () => {
    mockedProtectedApi.scopedSnapshot
      .mockRejectedValueOnce(authFailure)
      .mockRejectedValueOnce(authFailure)
      .mockResolvedValueOnce(snapshot(7))
    const retry = vi.fn().mockResolvedValue(undefined)
    const wait = vi.fn().mockResolvedValue(undefined)

    await expect(recoverProtectedRollMutation(7, retry, wait, protectedRollMutationApi)).resolves.toEqual({
      status: 'retried',
      value: undefined,
    })

    expect(mockedProtectedApi.scopedSnapshot).toHaveBeenCalledTimes(3)
    expect(wait).toHaveBeenCalledTimes(2)
    expect(retry).toHaveBeenCalledTimes(1)
  })

  it('refuses to replay after authoritative pending state advances', async () => {
    mockedProtectedApi.scopedSnapshot.mockResolvedValueOnce(snapshot(9))
    const retry = vi.fn()

    await expect(recoverProtectedRollMutation(7, retry, vi.fn(), protectedRollMutationApi)).resolves.toEqual({
      status: 'stale',
    })

    expect(retry).not.toHaveBeenCalled()
  })

  it('refuses to replay a rating whose card already reads as read', async () => {
    mockedProtectedApi.scopedSnapshot.mockResolvedValueOnce(snapshot(7, [
      // SAFETY: only the fields the recovery proof reads are exercised here.
      { issue_id: 100, status: 'read', rating: 4 } as RollScopedSnapshot['cards'][number],
    ]))
    const retry = vi.fn()

    await expect(recoverProtectedRollMutation(7, retry, vi.fn(), protectedRollMutationApi, 100)).resolves.toEqual({
      status: 'stale',
    })

    expect(retry).not.toHaveBeenCalled()
  })

  it('does not replay a mutation while the scoped recovery read is unavailable (503)', async () => {
    const unavailable = { response: { status: 503, data: { detail: 'service unavailable' } } }
    mockedProtectedApi.scopedSnapshot.mockRejectedValueOnce(unavailable)
    const retry = vi.fn()

    await expect(recoverProtectedRollMutation(7, retry, vi.fn(), protectedRollMutationApi)).rejects.toBe(unavailable)
    expect(retry).not.toHaveBeenCalled()
  })

  it('surfaces a definitive recovery failure without replaying', async () => {
    const revoked = { response: { status: 403, data: { detail: 'Revoked token' } } }
    mockedProtectedApi.scopedSnapshot.mockRejectedValueOnce(revoked)
    const retry = vi.fn()

    await expect(recoverProtectedRollMutation(7, retry, vi.fn(), protectedRollMutationApi)).rejects.toBe(revoked)
    expect(retry).not.toHaveBeenCalled()
  })
})
