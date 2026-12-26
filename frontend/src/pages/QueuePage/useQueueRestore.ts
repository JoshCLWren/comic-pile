import { useCallback, useState } from 'react'
import { useToast } from '../../contexts/useToast'
import { useRestoreExclusionGroup, useRestoreThread } from '../../hooks/useQueue'

interface UseQueueRestoreResult {
  handleRestore: (threadId: number, title?: string) => Promise<void>
  handleRestoreGroup: (groupId: number) => Promise<void>
  restoreError: string | null
  isRestoring: boolean
}

/**
 * Owns restoring an excluded series or exclusion group to the Queue, including
 * the inline error surfaced by the excluded-threads section.
 */
export function useQueueRestore(): UseQueueRestoreResult {
  const restoreMutation = useRestoreThread()
  const restoreGroupMutation = useRestoreExclusionGroup()
  const { showToast } = useToast()
  const [restoreError, setRestoreError] = useState<string | null>(null)

  const handleRestore = useCallback(
    async (threadId: number, title?: string) => {
      setRestoreError(null)
      try {
        await restoreMutation.mutate(threadId)
        showToast(
          title
            ? `Restored "${title}" at the top of the queue.`
            : 'Restored the series at the top of the queue.',
          'success',
        )
      } catch {
        setRestoreError(
          'Could not restore that series to the queue. Check your connection and try again.',
        )
      }
    },
    [restoreMutation, showToast],
  )

  const handleRestoreGroup = useCallback(
    async (groupId: number) => {
      setRestoreError(null)
      try {
        await restoreGroupMutation.mutate(groupId)
        showToast('Restored the removed group at the top of the queue.', 'success')
      } catch {
        setRestoreError(
          'Could not restore that group to the queue. Check your connection and try again.',
        )
      }
    },
    [restoreGroupMutation, showToast],
  )

  return {
    handleRestore,
    handleRestoreGroup,
    restoreError,
    isRestoring: restoreMutation.isPending || restoreGroupMutation.isPending,
  }
}
