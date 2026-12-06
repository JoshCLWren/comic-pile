import { describe, expect, it, vi } from 'vitest'
import { QueryClient } from '@tanstack/react-query'
import { invalidateAfterCoverRefresh } from '../query/coverRefreshEffects'
import { queryKeys } from '../query/queryKeys'

describe('invalidateAfterCoverRefresh', () => {
  it('refreshes the ambient showcase when a corrected cover is committed (#6267)', async () => {
    const client = new QueryClient()
    const invalidateQueries = vi.spyOn(client, 'invalidateQueries').mockResolvedValue()

    await invalidateAfterCoverRefresh(client)

    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.creators.ambientShowcase(),
    })
  })
})
