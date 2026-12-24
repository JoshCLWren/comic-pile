import { afterEach, describe, expect, it, vi } from 'vitest'
import { QueryClient, QueryObserver } from '@tanstack/react-query'
import {
  isAmbiguousNetworkFailure,
  reconcileAmbiguousRollMutation,
  reconcileAmbiguousRollOffer,
  reconcileAmbiguousRollRating,
  recoverProtectedRollMutation,
  refetchRollScopedResources,
  rollEventAdvanced,
  seedRollPendingSelectionFromLastRoll,
} from '../hooks/rollMutationReconciliation'
import { clearRollPendingSelection, readRollPendingSelection } from '../state/rollPendingSelection'
import { queryKeys } from '../query/queryKeys'
import type { DieStateResponse, EligibleIssueIdsResponse } from '../services/rollResourcesApi'

type LastRoll = DieStateResponse['last_roll']

function lastRoll(threadId: number, rolledAt: string): LastRoll {
  return { thread_id: threadId, issue_id: threadId * 10, issue_number: '1', result: 2, die: 6, rolled_at: rolledAt }
}

function dieState(roll: LastRoll): DieStateResponse {
  return { die: 6, ladder: [4, 6, 8, 10, 12, 20], default_die: 6, last_roll: roll }
}

function eligible(issueIds: number[]): EligibleIssueIdsResponse {
  return {
    die: 6,
    issue_ids: issueIds,
    thread_ids: [],
    pool_reason: 'ready',
    graph_status: 'ok',
    face_plan: { die: 6, comic_count: 0, requires_roll: false, resolving_faces: [], faces: [] },
  }
}

/**
 * A real QueryClient whose scoped Roll queries are observed (active), so
 * `invalidateQueries` refetches them through the supplied query functions.
 */
function scopedClient(options: {
  dieState: () => Promise<DieStateResponse>
  eligible: () => Promise<EligibleIssueIdsResponse>
}) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } })
  const observers = [
    new QueryObserver(client, { queryKey: queryKeys.roll.dieState(), queryFn: options.dieState }),
    new QueryObserver(client, { queryKey: queryKeys.roll.eligibleIssueIdsAll(), queryFn: options.eligible }),
  ]
  const unsubscribers = observers.map((observer) => observer.subscribe(() => {}))
  return {
    client,
    async primed() {
      await Promise.all(observers.map((observer) => observer.refetch()))
      return client
    },
    dispose() {
      unsubscribers.forEach((unsubscribe) => unsubscribe())
      client.clear()
    },
  }
}

const disposers: Array<() => void> = []
afterEach(() => {
  disposers.splice(0).forEach((dispose) => dispose())
  vi.restoreAllMocks()
})

function track<T extends { dispose: () => void }>(value: T): T {
  disposers.push(value.dispose)
  return value
}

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

  it('refetchRollScopedResources rejects when an active scoped refetch fails', async () => {
    let failDieState = false
    const harness = track(scopedClient({
      dieState: async () => {
        if (failDieState) throw new Error('die-state unavailable')
        return dieState(null)
      },
      eligible: async () => eligible([1]),
    }))
    const client = await harness.primed()

    await expect(refetchRollScopedResources(client)).resolves.toBeUndefined()
    failDieState = true
    await expect(refetchRollScopedResources(client)).rejects.toThrow('die-state unavailable')
  })

  it('recovery backs off on a failed scoped refetch instead of retrying immediately', async () => {
    let dieStateCalls = 0
    const harness = track(scopedClient({
      dieState: async () => {
        dieStateCalls += 1
        // The first recovery refetch fails like an expired session.
        if (dieStateCalls === 2) throw Object.assign(new Error('expired'), { response: { status: 401 } })
        return dieState(null)
      },
      eligible: async () => eligible([1]),
    }))
    const client = await harness.primed()
    const fetchSpy = vi.spyOn(globalThis, 'fetch')
    const wait = vi.fn(async () => {})
    const retry = vi.fn(async () => 'rated')

    await expect(recoverProtectedRollMutation(retry, { queryClient: client, wait }))
      .resolves.toEqual({ status: 'retried', value: 'rated' })
    expect(wait).toHaveBeenCalledTimes(1)
    expect(wait).toHaveBeenCalledWith(250)
    expect(retry).toHaveBeenCalledTimes(1)
    const urls = fetchSpy.mock.calls.map((call) => String(call[0]))
    expect(urls.some((url) => url.includes('/v2/roll/bootstrap'))).toBe(false)
    expect(urls.some((url) => url.includes('/v2/readingSessions'))).toBe(false)
  })

  it('leaves an ambiguous mutation unresolved without a commit proof', async () => {
    const harness = track(scopedClient({
      dieState: async () => dieState(null),
      eligible: async () => eligible([1]),
    }))
    const client = await harness.primed()

    await expect(reconcileAmbiguousRollMutation(client)).resolves.toEqual({ committed: false })
    await expect(reconcileAmbiguousRollMutation(client, () => true)).resolves.toEqual({ committed: true })
  })

  it('proves an ambiguous rating only when the rated issue leaves the refetched pool', async () => {
    let pool = [11, 12]
    const harness = track(scopedClient({
      dieState: async () => dieState(null),
      eligible: async () => eligible(pool),
    }))
    const client = await harness.primed()

    // Timed out before commit: the issue is still eligible, so it stays pending.
    await expect(reconcileAmbiguousRollRating(11, client)).resolves.toEqual({ committed: false })

    // Committed: the rated issue is read and no longer eligible.
    pool = [12, 13]
    await expect(reconcileAmbiguousRollRating(11, client)).resolves.toEqual({ committed: true })

    // An issue that was never in the cached pool cannot be proven either way.
    await expect(reconcileAmbiguousRollRating(99, client)).resolves.toEqual({ committed: false })
  })

  it('keeps an ambiguous rating unresolved when the pool refetch fails', async () => {
    let failEligible = false
    const harness = track(scopedClient({
      dieState: async () => dieState(null),
      eligible: async () => {
        if (failEligible) throw new Error('eligible unavailable')
        return eligible([11])
      },
    }))
    const client = await harness.primed()
    failEligible = true

    await expect(reconcileAmbiguousRollRating(11, client)).rejects.toThrow('eligible unavailable')
  })

  it('records the passed snooze only when a newer roll event proves the offer', async () => {
    globalThis.document.cookie = 'comicpile_roll_snoozes=; expires=Thu, 01 Jan 1970 00:00:00 GMT; path=/'
    let roll = lastRoll(7, '2026-12-11T10:00:00.000Z')
    const harness = track(scopedClient({
      dieState: async () => dieState(roll),
      eligible: async () => eligible([1]),
    }))
    const client = await harness.primed()
    const onCommitted = vi.fn()

    const notCommitted = await reconcileAmbiguousRollOffer(7, client, { onCommitted })
    expect(notCommitted.committed).toBe(false)
    expect(onCommitted).not.toHaveBeenCalled()
    expect(globalThis.document.cookie).not.toContain('%5B7%5D')

    roll = lastRoll(9, '2026-12-11T10:05:00.000Z')
    const committed = await reconcileAmbiguousRollOffer(7, client, { onCommitted })
    expect(committed.committed).toBe(true)
    expect(onCommitted).toHaveBeenCalledTimes(1)
    expect(globalThis.document.cookie).toContain('%5B7%5D')
  })

  it('treats only a new roll event as offer proof', () => {
    const first = lastRoll(7, '2026-12-11T10:00:00.000Z')
    expect(rollEventAdvanced(first, first)).toBe(false)
    expect(rollEventAdvanced(first, null)).toBe(false)
    expect(rollEventAdvanced(null, first)).toBe(true)
    expect(rollEventAdvanced(first, lastRoll(7, '2026-12-11T10:01:00.000Z'))).toBe(true)
    expect(rollEventAdvanced(first, lastRoll(8, '2026-12-11T10:00:00.000Z'))).toBe(true)
  })

  it('seeds the winner from the newest roll event and its cached card', () => {
    const client = new QueryClient()
    try {
      client.setQueryData(queryKeys.roll.dieState(), dieState(lastRoll(9, '2026-12-11T10:05:00.000Z')))
      expect(seedRollPendingSelectionFromLastRoll(client, 1)).toBeNull()
      expect(readRollPendingSelection(1)).toBeNull()

      client.setQueryData(queryKeys.roll.issueCards([90]), {
        items: [{ issue_id: 90, thread_id: 9, thread_title: 'Doom Patrol', issue_number: '4' }],
      })
      expect(seedRollPendingSelectionFromLastRoll(client, 1)).toMatchObject({
        threadId: 9,
        issueId: 90,
        title: 'Doom Patrol',
        result: 2,
        issueNumber: '4',
      })
      expect(readRollPendingSelection(1)?.threadId).toBe(9)
    } finally {
      clearRollPendingSelection(1)
      client.clear()
    }
  })
})
