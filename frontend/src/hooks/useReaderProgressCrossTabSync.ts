import { useEffect } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { invalidateAfterReaderProgress } from '../query/cacheEffects'
import { subscribeToCrossTabChanges } from '../query/crossTabDataSync'

/**
 * Reconcile reader progress committed in another tab (#6159).
 *
 * A bulk read, undo or restore changes Roll eligibility, Queue rows, Reading
 * List readers and History in every tab, not only the one that pressed the
 * button. The writing tab announces one bounded event; this subscriber cancels
 * reads that started before that commit and invalidates the shared
 * reader-progress prefixes once, so each surface issues at most its own single
 * request and no per-row fetch or new fetch hook is introduced.
 *
 * The subscription is best-effort: browsers without `BroadcastChannel` fall
 * back to the existing resume/visibility recovery.
 */
export function useReaderProgressCrossTabSync(enabled = true): void {
  const client = useQueryClient()

  useEffect(() => {
    if (!enabled) return
    return subscribeToCrossTabChanges((change) => {
      if (change.type === 'reader-progress-changed') {
        void invalidateAfterReaderProgress(client, { cancelInFlight: true })
      }
    })
  }, [client, enabled])
}
