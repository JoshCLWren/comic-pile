import { QueryClient } from '@tanstack/react-query'
import { describe, expect, it, vi } from 'vitest'
import {
  isAuthenticationMutationFailure,
  isRecoverableMutationFailure,
  recoverProtectedRollMutation,
} from '../hooks/rollMutationReconciliation'
import { queryKeys } from '../query/queryKeys'

const RECOVERABLE_STATUSES = [401, 403, 503] as const

type MutationFailure = { response: { status: number; data?: { detail: string } } }

function recoverableFailure(status: number): MutationFailure {
  return status === 403
    ? { response: { status, data: { detail: 'Not authenticated' } } }
    : { response: { status } }
}

describe('protected Roll mutation recovery (#6497)', () => {
  it('recognizes authentication-shaped mutation failures', () => {
    expect(isAuthenticationMutationFailure({ response: { status: 401 } })).toBe(true)
    expect(isAuthenticationMutationFailure(recoverableFailure(403))).toBe(true)
    expect(isAuthenticationMutationFailure({ response: { status: 403, data: { detail: 'Forbidden' } } })).toBe(false)
    expect(isAuthenticationMutationFailure({ response: { status: 500 } })).toBe(false)
  })

  it('recognizes 401, 403 and 503 as recoverable, but not other statuses', () => {
    for (const status of RECOVERABLE_STATUSES) {
      expect(isRecoverableMutationFailure(recoverableFailure(status))).toBe(true)
    }
    expect(isRecoverableMutationFailure({ response: { status: 500 } })).toBe(false)
    expect(isRecoverableMutationFailure(new Error('network'))).toBe(false)
  })

  for (const status of RECOVERABLE_STATUSES) {
    it(`recovers after ${status} by refetching scoped resources, never bootstrap or session-init`, async () => {
      const client = new QueryClient()
      const invalidate = vi
        .spyOn(client, 'invalidateQueries')
        .mockRejectedValueOnce(recoverableFailure(status))
        .mockResolvedValue(undefined)
      const fetchSpy = vi.spyOn(globalThis, 'fetch').mockResolvedValue(new Response())
      const retry = vi.fn().mockResolvedValue({ ok: true })
      const wait = vi.fn().mockResolvedValue(undefined)

      try {
        await expect(
          recoverProtectedRollMutation(retry, { queryClient: client, wait }),
        ).resolves.toEqual({ status: 'retried', value: { ok: true } })

        expect(wait).toHaveBeenCalledWith(250)
        expect(retry).toHaveBeenCalledTimes(1)
        expect(invalidate).toHaveBeenCalledWith(
          { queryKey: queryKeys.roll.dieState(), exact: true },
          { throwOnError: true },
        )
        expect(invalidate).toHaveBeenCalledWith(
          { queryKey: queryKeys.roll.eligibleIssueIdsAll() },
          { throwOnError: true },
        )
        expect(invalidate).toHaveBeenCalledWith({
          queryKey: queryKeys.roll.issueCardsAll(),
        })

        const urls = fetchSpy.mock.calls.map((call) => String(call[0]))
        expect(urls.some((url) => url.includes('/v2/roll/bootstrap'))).toBe(false)
        expect(urls.some((url) => url.includes('/v2/readingSessions'))).toBe(false)
      } finally {
        fetchSpy.mockRestore()
        invalidate.mockRestore()
      }
    })
  }

  it('returns stale without replaying when the caller reports the mutation is stale', async () => {
    const client = new QueryClient()
    vi.spyOn(client, 'invalidateQueries').mockResolvedValue(undefined)
    const retry = vi.fn()
    const isStale = vi.fn().mockReturnValue(true)

    await expect(
      recoverProtectedRollMutation(retry, { queryClient: client, isStale }),
    ).resolves.toEqual({ status: 'stale' })

    expect(isStale).toHaveBeenCalledTimes(1)
    expect(retry).not.toHaveBeenCalled()
  })

  it('surfaces a definitive scoped-resource failure without replaying', async () => {
    const client = new QueryClient()
    const failure = { response: { status: 500 } }
    vi.spyOn(client, 'invalidateQueries').mockRejectedValue(failure)
    const retry = vi.fn()

    await expect(
      recoverProtectedRollMutation(retry, { queryClient: client, wait: vi.fn() }),
    ).rejects.toBe(failure)

    expect(retry).not.toHaveBeenCalled()
  })
})
