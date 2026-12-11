import { describe, expect, it, vi } from 'vitest'
import { QueryClient } from '@tanstack/react-query'
import {
  isAmbiguousNetworkFailure,
  publishRollScopedResourcesReconciled,
  reconcileAmbiguousRollMutation,
  reconcileAmbiguousRollOffer,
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

  it('honors an explicit commit check without changing the scoped refresh', async () => {
    const queryClient = new QueryClient()
    const invalidateSpy = vi.spyOn(queryClient, 'invalidateQueries').mockResolvedValue(undefined)

    await expect(reconcileAmbiguousRollMutation(queryClient, () => false))
      .resolves.toEqual({ committed: false })
    expect(invalidateSpy).toHaveBeenCalledTimes(3)
  })

  it('records the passed snooze only for a committed ambiguous offer', async () => {
    globalThis.document.cookie = 'comicpile_roll_snoozes=; expires=Thu, 01 Jan 1970 00:00:00 GMT; path=/'
    const queryClient = new QueryClient()
    vi.spyOn(queryClient, 'invalidateQueries').mockResolvedValue(undefined)
    const onCommitted = vi.fn()

    const notCommitted = await reconcileAmbiguousRollOffer(7, queryClient, {
      isCommitted: () => false,
      onCommitted,
    })
    expect(notCommitted.committed).toBe(false)
    expect(onCommitted).not.toHaveBeenCalled()
    expect(globalThis.document.cookie).not.toContain('%5B7%5D')

    const committed = await reconcileAmbiguousRollOffer(7, queryClient, { onCommitted })
    expect(committed.committed).toBe(true)
    expect(onCommitted).toHaveBeenCalledTimes(1)
    expect(globalThis.document.cookie).toContain('%5B7%5D')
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

  it('does not dispatch a reconciliation event when CustomEvent is unavailable', () => {
    const reconciled = vi.fn()
    window.addEventListener(ROLL_SCOPED_RESOURCES_RECONCILED_EVENT, reconciled)
    vi.stubGlobal('CustomEvent', undefined)
    try {
      expect(() => publishRollScopedResourcesReconciled()).not.toThrow()
      expect(reconciled).not.toHaveBeenCalled()
    } finally {
      vi.unstubAllGlobals()
      window.removeEventListener(ROLL_SCOPED_RESOURCES_RECONCILED_EVENT, reconciled)
    }
  })
})
