import { describe, expect, it, vi } from 'vitest'
import { QueryClient } from '@tanstack/react-query'
import { invalidateAfterCoverRefresh } from '../query/coverRefreshEffects'
import { invalidateAfterIssueMappingChange } from '../query/cacheEffects'
import { queryKeys } from '../query/queryKeys'

describe('ambient showcase invalidation', () => {
  it('refreshes the ambient showcase after a mapping change (#6267)', async () => {
    const client = new QueryClient()
    const invalidateQueries = vi.spyOn(client, 'invalidateQueries').mockResolvedValue()

    await invalidateAfterIssueMappingChange(client)

    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.creators.ambientShowcase(),
    })
  })

  it('refreshes the ambient showcase through a corrected cover refresh (#6267)', async () => {
    const client = new QueryClient()
    const invalidateQueries = vi.spyOn(client, 'invalidateQueries').mockResolvedValue()

    await invalidateAfterCoverRefresh(client)

    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.creators.ambientShowcase(),
    })
  })
})
