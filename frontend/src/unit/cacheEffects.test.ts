import { describe, expect, it, vi } from 'vitest'
import { QueryClient } from '@tanstack/react-query'
import {
  invalidateAfterIssueEdit,
  invalidateAfterIssueMappingChange,
  invalidateAfterUndo,
  invalidateReadingPlanReader,
} from '../query/cacheEffects'
import { invalidateAfterDuplicateReconciliation } from '../query/recoveryCacheEffects'
import { queryKeys } from '../query/queryKeys'

function spiedClient() {
  const client = new QueryClient()
  return {
    client,
    cancelQueries: vi.spyOn(client, 'cancelQueries').mockResolvedValue(),
    invalidateQueries: vi.spyOn(client, 'invalidateQueries').mockResolvedValue(),
    resetQueries: vi.spyOn(client, 'resetQueries').mockResolvedValue(),
  }
}

describe('invalidateReadingPlanReader', () => {
  it('invalidates the requested reading plan reader query', async () => {
    const client = new QueryClient()
    const invalidateQueries = vi.spyOn(client, 'invalidateQueries').mockResolvedValue()

    await invalidateReadingPlanReader(client, 42)

    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.readingPlans.reader(42),
    })
  })
})

describe('recovery cache effects (#6159)', () => {
  it('reconciles Roll, Queue, list reader and History after a mapping change', async () => {
    const { client, invalidateQueries } = spiedClient()

    await invalidateAfterIssueMappingChange(client)

    for (const key of [
      queryKeys.roll.bootstrap(),
      queryKeys.roll.eligibleIssueIdsAll(),
      queryKeys.roll.issueCardsAll(),
      queryKeys.queue.all,
      queryKeys.customCBLs.all,
      queryKeys.readingPlans.all,
      queryKeys.issueCards.all,
      queryKeys.thread.all,
      queryKeys.activity.all,
    ]) {
      expect(invalidateQueries).toHaveBeenCalledWith(
        expect.objectContaining({ queryKey: key }),
      )
    }
  })

  it('reconciles the read-state surfaces a duplicate reconciliation rewrites', async () => {
    const { client, invalidateQueries, resetQueries } = spiedClient()

    await invalidateAfterDuplicateReconciliation(client)

    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.issueDuplicateReconciliation.all,
    })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.readingGraph.all })
    // The shared reversal resets the paginated Queue and refreshes Roll,
    // History, list readers and plans without one request per merged row.
    expect(resetQueries).toHaveBeenCalledWith({ queryKey: queryKeys.queue.pages() })
    for (const key of [
      queryKeys.roll.bootstrap(),
      queryKeys.activity.all,
      queryKeys.customCBLs.all,
      queryKeys.readingPlans.all,
      queryKeys.readerStats.all,
    ]) {
      expect(invalidateQueries).toHaveBeenCalledWith(
        expect.objectContaining({ queryKey: key }),
      )
    }
  })

  it('reconciles reactivated series and reader context on undo', async () => {
    const { client, invalidateQueries } = spiedClient()

    await invalidateAfterUndo(client)

    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.completed.pages() })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.readerContext.all })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.activity.all })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.roll.bootstrap(), exact: true })
  })

  it('reconciles every reader prefix for a committed issue edit', async () => {
    const { client, invalidateQueries } = spiedClient()

    await invalidateAfterIssueEdit(client, 42)

    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.thread.all })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.activity.all })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.readingPlans.all })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.customCBLs.all })
  })

  it('leaves recovery prefixes invalidated so a retry or reload refetches once', async () => {
    const client = new QueryClient()
    const invalidated = [
      queryKeys.roll.bootstrap(),
      queryKeys.activity.all,
      queryKeys.customCBLs.readers(),
      queryKeys.readingPlans.all,
    ]
    for (const queryKey of [...invalidated, queryKeys.queue.pages()]) {
      client.setQueryData(queryKey, {})
    }

    await invalidateAfterUndo(client)

    // The paginated Queue is reset, so a reload starts a fresh first page
    // instead of replaying pre-undo cursors.
    expect(client.getQueryData(queryKeys.queue.pages())).toBeUndefined()
    for (const queryKey of invalidated) {
      expect(client.getQueryState(queryKey)?.isInvalidated).toBe(true)
    }
  })
})
