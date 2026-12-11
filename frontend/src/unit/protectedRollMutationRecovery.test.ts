import { beforeEach, describe, expect, it, vi } from 'vitest'
import { QueryClient } from '@tanstack/react-query'
import {
  isAuthenticationMutationFailure,
  recoverProtectedRollMutation,
  refetchRollScopedResources,
} from '../hooks/rollMutationReconciliation'
import { queryKeys } from '../query/queryKeys'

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

  it.each([401, 403, 503])(
    'recovery after %s refetches scoped resources and makes no bootstrap/session requests',
    async (status) => {
      const queryClient = new QueryClient()
      const invalidateSpy = vi.spyOn(queryClient, 'invalidateQueries').mockResolvedValue(undefined)
      const fetchSpy = vi.spyOn(globalThis, 'fetch')
      const retry = vi.fn().mockResolvedValue(undefined)
      const wait = vi.fn().mockResolvedValue(undefined)

      // Seed a recoverable failure on the first scoped refetch attempt, then succeed.
      invalidateSpy
        .mockRejectedValueOnce({ response: { status } })
        .mockResolvedValue(undefined)

      await expect(
        recoverProtectedRollMutation(retry, { wait, queryClient }),
      ).resolves.toEqual({ status: 'retried', value: undefined })

      expect(invalidateSpy).toHaveBeenCalledWith({
        queryKey: queryKeys.roll.dieState(),
        exact: true,
      })
      expect(invalidateSpy).toHaveBeenCalledWith({
        queryKey: queryKeys.roll.eligibleIssueIdsAll(),
      })
      expect(invalidateSpy).toHaveBeenCalledWith({
        queryKey: queryKeys.roll.issueCardsAll(),
      })
      expect(retry).toHaveBeenCalledTimes(1)
      // No direct HTTP calls to bootstrap or readingSessions from recovery itself.
      const urls = fetchSpy.mock.calls.map((c) => String(c[0]))
      expect(urls.some((u) => u.includes('/v2/roll/bootstrap'))).toBe(false)
      expect(urls.some((u) => u.includes('/v2/readingSessions'))).toBe(false)
      fetchSpy.mockRestore()
    },
  )

  it('refetchRollScopedResources targets die-state, eligible-issue-ids and cards only', async () => {
    const queryClient = new QueryClient()
    const invalidateSpy = vi.spyOn(queryClient, 'invalidateQueries').mockResolvedValue(undefined)

    await refetchRollScopedResources(queryClient)

    expect(invalidateSpy).toHaveBeenCalledTimes(3)
    expect(invalidateSpy).toHaveBeenNthCalledWith(1, {
      queryKey: queryKeys.roll.dieState(),
      exact: true,
    })
    expect(invalidateSpy).toHaveBeenNthCalledWith(2, {
      queryKey: queryKeys.roll.eligibleIssueIdsAll(),
    })
    expect(invalidateSpy).toHaveBeenNthCalledWith(3, {
      queryKey: queryKeys.roll.issueCardsAll(),
    })
  })
})
