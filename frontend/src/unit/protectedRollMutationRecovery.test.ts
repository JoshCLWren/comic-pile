import { renderHook } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { protectedRollMutationApi } from '../services/protectedRollMutationApi'
import { recoverProtectedRollMutation } from '../hooks/rollMutationReconciliation'
import { queryKeys } from '../query/queryKeys'
import { vi } from 'vitest'
import { makeClient } from './test-utils'

describe('protectedRollMutationRecovery', () => {
  let queryClient: QueryClient
  let wrapper: React.FC<{ children: React.ReactNode }>
  
  beforeEach(() => {
    queryClient = makeClient()
    wrapper = ({ children }) => (
      <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
    )
  })
  
  it('recovers after 401/403/503 by refetching scoped resources, not bootstrap', async () => {
    const mockMutation = vi.fn().mockResolvedValue({ success: true })
    protectedRollMutationApi.bootstrap = vi.fn().mockRejectedValue({ response: { status: 401 } })
    
    const { result } = renderHook(() => recoverProtectedRollMutation(mockMutation, {
      queryClient,
      wait: vi.fn().mockResolvedValue(undefined),
    }), { wrapper })
    
    await result.current
    
    // Should have called refetchRollScopedResources, NOT bootstrap API
    expect(protectedRollMutationApi.bootstrap).not.toHaveBeenCalled()
    expect(queryClient.invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.roll.dieState(), exact: true })
    expect(queryClient.invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.roll.eligibleIssueIdsAll() })
    expect(queryClient.invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.roll.issueCardsAll() })
  })
  
  it('returns stale when isStale predicate returns true', async () => {
    const mockMutation = vi.fn().mockResolvedValue({ success: true })
    
    const isStale = vi.fn().mockReturnValue(true)
    
    const { result } = renderHook(() => recoverProtectedRollMutation(mockMutation, {
      queryClient,
      isStale,
      wait: vi.fn().mockResolvedValue(undefined),
    }), { wrapper })
    
    const recovery = await result.current
    
    expect(recovery.status).toBe('stale')
    expect(isStale).toHaveBeenCalled()
  })
})
