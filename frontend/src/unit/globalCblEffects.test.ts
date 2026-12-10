import { describe, expect, it, vi } from 'vitest'
import { QueryClient } from '@tanstack/react-query'
import { invalidateAfterGlobalCblDefinitionMutation } from '../query/globalCblEffects'
import { queryKeys } from '../query/queryKeys'

function spiedClient() {
  const client = new QueryClient()
  return {
    client,
    invalidateQueries: vi.spyOn(client, 'invalidateQueries').mockResolvedValue(),
  }
}

describe('invalidateAfterGlobalCblDefinitionMutation', () => {
  it('refreshes discovery, detail, and every adopter reader view without dropping personal state', async () => {
    const { client, invalidateQueries } = spiedClient()

    await invalidateAfterGlobalCblDefinitionMutation(client, { definitionId: 7, participationListId: 5 })

    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.globalCblDefinitions.all })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.customCBLs.list(), exact: true })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.globalCblDefinitions.detail(7) })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.customCBLs.detail(5) })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.customCBLs.reader(5) })
    // Every adopter's reader view refreshes authored data; personal UI state is never cleared.
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.customCBLs.readers() })
    expect(invalidateQueries).not.toHaveBeenCalledWith({ queryKey: queryKeys.customCBLs.all })
  })

  it('falls back to the full CBL list when no participation list is known', async () => {
    const { client, invalidateQueries } = spiedClient()

    await invalidateAfterGlobalCblDefinitionMutation(client, { definitionId: 7 })

    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.globalCblDefinitions.all })
    expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.customCBLs.all })
    expect(invalidateQueries).not.toHaveBeenCalledWith({ queryKey: queryKeys.customCBLs.readers() })
  })
})
