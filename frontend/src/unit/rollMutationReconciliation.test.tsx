import { describe, expect, it, vi } from 'vitest'
import { QueryClient } from '@tanstack/react-query'
import {
  isAmbiguousNetworkFailure,
  reconcileAmbiguousRollMutation,
  refetchRollScopedResources,
  ROLL_SCOPED_RESOURCES_RECONCILED_EVENT,
} from '../hooks/rollMutationReconciliation'
import { queryKeys } from '../query/queryKeys'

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

  it('reconciles ambiguous mutations by refetching scoped resources (no bootstrap/session POST)', async () => {
    const queryClient = new QueryClient()
    const invalidateSpy = vi.spyOn(queryClient, 'invalidateQueries').mockResolvedValue(undefined)
    const fetchSpy = vi.spyOn(globalThis, 'fetch')
    const events: Event[] = []
    const handler = (e: Event) => events.push(e)
    window.addEventListener(ROLL_SCOPED_RESOURCES_RECONCILED_EVENT, handler)

    try {
      const result = await reconcileAmbiguousRollMutation(queryClient)
      expect(result).toEqual({ committed: true })
      expect(invalidateSpy).toHaveBeenCalledWith({ queryKey: queryKeys.roll.dieState(), exact: true })
      expect(invalidateSpy).toHaveBeenCalledWith({ queryKey: queryKeys.roll.eligibleIssueIdsAll() })
      expect(invalidateSpy).toHaveBeenCalledWith({ queryKey: queryKeys.roll.issueCardsAll() })
      expect(events).toHaveLength(1)
      const urls = fetchSpy.mock.calls.map((c) => String(c[0]))
      expect(urls.some((u) => u.includes('/v2/roll/bootstrap'))).toBe(false)
      expect(urls.some((u) => u.includes('/v2/readingSessions'))).toBe(false)
    } finally {
      window.removeEventListener(ROLL_SCOPED_RESOURCES_RECONCILED_EVENT, handler)
      fetchSpy.mockRestore()
    }
  })

  it('refetchRollScopedResources invalidates die-state, eligible-issue-ids and cards', async () => {
    const queryClient = new QueryClient()
    const invalidateSpy = vi.spyOn(queryClient, 'invalidateQueries').mockResolvedValue(undefined)
    await refetchRollScopedResources(queryClient)
    expect(invalidateSpy.mock.calls).toEqual([
      [{ queryKey: queryKeys.roll.dieState(), exact: true }],
      [{ queryKey: queryKeys.roll.eligibleIssueIdsAll() }],
      [{ queryKey: queryKeys.roll.issueCardsAll() }],
    ])
  })
})
