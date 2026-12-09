import { beforeEach, expect, it, vi } from 'vitest'
import { QueryClient } from '@tanstack/react-query'
import { invalidateRollResourcesOnNavigation } from '../query/cacheEffects'
import { queryKeys } from '../query/queryKeys'

const queryClient = new QueryClient()

beforeEach(() => {
  vi.clearAllMocks()
  vi.spyOn(queryClient, 'invalidateQueries').mockResolvedValue(undefined)
})

it('marks the scoped Roll resources stale without refetching on navigation', async () => {
  await invalidateRollResourcesOnNavigation(queryClient)

  expect(queryClient.invalidateQueries).toHaveBeenCalledWith({
    queryKey: queryKeys.roll.dieState(),
    exact: true,
    refetchType: 'none',
  })
  expect(queryClient.invalidateQueries).toHaveBeenCalledWith({
    queryKey: queryKeys.roll.eligibleIssueIdsAll(),
    refetchType: 'none',
  })
  expect(queryClient.invalidateQueries).toHaveBeenCalledWith({
    queryKey: queryKeys.roll.issueCardsAll(),
    refetchType: 'none',
  })
})

it('never triggers an eager refetch on navigation', async () => {
  // refetchType: 'none' avoids an eager HTTP request on navigation; the
  // scoped queries refetch on the next active use (returning to Roll).
  vi.mocked(queryClient.invalidateQueries).mockImplementation(async (options) => {
    if (options?.refetchType !== 'none') {
      throw new Error('Refetch should not be triggered')
    }
  })

  await invalidateRollResourcesOnNavigation(queryClient)

  expect(queryClient.invalidateQueries).toHaveBeenCalledTimes(3)
})
