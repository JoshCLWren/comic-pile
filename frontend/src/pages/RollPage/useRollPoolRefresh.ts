import { useCallback } from 'react'
import type { QueryClient } from '@tanstack/react-query'
import { useToast } from '../../contexts/useToast'
import { getApiErrorDetail } from '../../utils/apiError'
import { refetchRollScopedResources } from '../../query/rollCacheEffects'

export interface UseRollPoolRefresh {
  /** Refresh the scoped Roll resources (die-state, eligible ids, cards). */
  refetchRollPool: () => Promise<void>
  /** Fire-and-forget pool refresh used by retry buttons. */
  retryPoolRefresh: () => void
  /** Shows the snooze-refresh-failed toast with a refresh-only retry. */
  reportSnoozeRefreshFailed: (refreshError: unknown) => void
}

/**
 * One refresh entry point for every Roll surface plus the snooze-refresh
 * failure surface. Retrying a failed refresh must never repeat the committed
 * snooze: the retry only re-authoritative-scopes the pool, it never re-snoozes.
 */
export function useRollPoolRefresh({
  queryClient,
  snoozeMutation,
}: {
  queryClient: QueryClient
  snoozeMutation: { retryRefresh: () => Promise<boolean> }
}): UseRollPoolRefresh {
  const { showToast } = useToast()

  const refetchRollPool = useCallback(async () => {
    await refetchRollScopedResources(queryClient)
  }, [queryClient])

  const retryPoolRefresh = useCallback(() => {
    void refetchRollPool()
  }, [refetchRollPool])

  const retrySnoozeRefresh = snoozeMutation.retryRefresh

  const reportSnoozeRefreshFailed = useCallback((refreshError: unknown) => {
    showToast(
      `Snoozed, but the Roll pool did not refresh. ${getApiErrorDetail(refreshError)}`,
      'error',
      {
        label: 'Retry refresh',
        onClick: () => {
          void retrySnoozeRefresh()
        },
      },
    )
  }, [showToast, retrySnoozeRefresh])

  return { refetchRollPool, retryPoolRefresh, reportSnoozeRefreshFailed }
}
