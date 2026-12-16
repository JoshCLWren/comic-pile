import { QueryClient } from '@tanstack/react-query'
import { describe, expect, it, vi } from 'vitest'
import { invalidateAfterSeriesMappingCommit } from '../query/seriesMappingCacheEffects'
import { queryKeys } from '../query/queryKeys'

function createSpiedClient() {
  const client = new QueryClient()
  const invalidateQueries = vi.spyOn(client, 'invalidateQueries').mockResolvedValue()
  const cancelQueries = vi.spyOn(client, 'cancelQueries').mockResolvedValue()
  return { client, invalidateQueries, cancelQueries }
}

describe('invalidateAfterSeriesMappingCommit', () => {
  // #6346: a series-mapping commit writes confirmed issue identities and
  // covers. It must refresh the card, Queue, issue-intelligence and ambient
  // showcase projections without discarding Roll bootstrap, session/history or
  // excluded state.
  it('touches only the card, Queue, issue-intelligence, affinity and showcase keys', async () => {
    const { client, invalidateQueries, cancelQueries } = createSpiedClient()

    await invalidateAfterSeriesMappingCommit(client, [2, 3])

    const keys = invalidateQueries.mock.calls.map(([filters]) => filters?.queryKey)
    expect(keys).toHaveLength(7)
    expect(keys).toEqual(
      expect.arrayContaining([
        queryKeys.comicVine.issueIntelligence(2),
        queryKeys.comicVine.issueIntelligence(3),
        queryKeys.queue.pages(),
        queryKeys.roll.issueCardsAll(),
        queryKeys.issueCards.all,
        queryKeys.creators.showcase(),
        queryKeys.affinity.all,
      ]),
    )
    // Nothing outside the owned spaces may be invalidated.
    for (const key of keys) {
      const head = String(key?.[0] ?? '')
      expect(['comicVine', 'queue', 'roll', 'issueCards', 'creators', 'affinity']).toContain(head)
      if (head === 'roll') expect(key).toEqual(queryKeys.roll.issueCardsAll())
      if (head === 'queue') expect(key).toEqual(queryKeys.queue.pages())
      if (head === 'creators') expect(key).toEqual(queryKeys.creators.showcase())
    }
    // The previous identity's in-flight request is canceled before its bucket
    // is cleared, so a late response cannot repaint the old cover (#5695).
    expect(cancelQueries).toHaveBeenCalledTimes(3)
    expect(cancelQueries).toHaveBeenCalledWith({ queryKey: queryKeys.affinity.all })
  })
})
