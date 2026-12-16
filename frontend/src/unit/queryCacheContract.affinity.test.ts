import { QueryClient, QueryObserver } from '@tanstack/react-query'
import { describe, expect, it, vi } from 'vitest'
import {
  applyCommittedCblAdoption,
  invalidateAfterReaderProgress,
  invalidateReadingListsAfterCrossTabChange,
} from '../query/cacheEffects'
import { queryKeys } from '../query/queryKeys'

describe('Reading List membership affinity invalidation', () => {
  it.each([
    ['adoption', (client: QueryClient) => applyCommittedCblAdoption(client, 42)],
    ['cross-tab', invalidateReadingListsAfterCrossTabChange],
  ] as const)('cancels stale estimates, then invalidates, without delaying %s', async (_, apply) => {
    const client = new QueryClient()
    const affinity = { queryKey: queryKeys.affinity.all }
    let cancelled!: () => void
    const cancelling = new Promise<void>(resolve => { cancelled = resolve })
    const cancelQueries = vi.spyOn(client, 'cancelQueries').mockImplementation(
      filters => filters?.queryKey === affinity.queryKey ? cancelling : Promise.resolve(),
    )
    const invalidateQueries = vi.spyOn(client, 'invalidateQueries')
    await apply(client)
    expect(cancelQueries).toHaveBeenCalledWith(affinity)
    expect(invalidateQueries).not.toHaveBeenCalledWith(affinity)
    cancelled()
    await cancelling
    expect(invalidateQueries).toHaveBeenCalledWith(affinity)
  })
  it('does not await a replacement prediction after a read save', async () => {
    const client = new QueryClient()
    const key = queryKeys.affinity.detail(42, 1)
    let finishOld!: (value: number) => void
    let finishReplacement!: (value: number) => void
    const before = new Promise<number>(resolve => { finishOld = resolve })
    const after = new Promise<number>(resolve => { finishReplacement = resolve })
    const queryFn = vi.fn<() => Promise<number>>().mockReturnValueOnce(before).mockReturnValueOnce(after)
    const observer = new QueryObserver(client, { queryKey: key, queryFn })
    const unsubscribe = observer.subscribe(() => undefined)
    try {
      expect(queryFn).toHaveBeenCalledTimes(1)
      await invalidateAfterReaderProgress(client)
      await vi.waitFor(() => expect(queryFn).toHaveBeenCalledTimes(2))
      expect(client.getQueryState(key)?.fetchStatus).toBe('fetching')
      finishReplacement(4.5)
      await vi.waitFor(() => expect(client.getQueryData(key)).toBe(4.5))
      finishOld(2)
      await before
      expect(client.getQueryData(key)).toBe(4.5)
    } finally {
      unsubscribe()
      client.clear()
    }
  })
})
