import { useCallback, useState } from 'react'
import type { CustomCBL } from '../services/api-custom-cbl'

/** A failed presentation read after a write that already succeeded. */
export interface ReplacementListRefreshError {
  listId: number
  message: string
}

/**
 * Keep post-write follow-up reads separate from the write outcome.
 *
 * The caller has already recorded the server response (including its Undo
 * snapshot). A failed re-read only needs a reload path; it must never trigger a
 * repeat of the successful write or be reported as a mutation failure.
 */
export function useReplacementListRefresh(
  adopt: (listId: number) => Promise<CustomCBL>,
) {
  const [refreshError, setRefreshError] = useState<ReplacementListRefreshError | null>(null)

  const refreshCommittedList = useCallback(async (listId: number) => {
    try {
      await adopt(listId)
      setRefreshError(null)
    } catch {
      // Only the read is retried; the write already succeeded.
      setRefreshError({
        listId,
        message: 'The latest Reading List state could not be reloaded. Retry to refresh it; the saved write and its Undo are unchanged.',
      })
    }
  }, [adopt])

  const clearRefreshError = useCallback(() => setRefreshError(null), [])

  return { refreshError, refreshCommittedList, clearRefreshError }
}
