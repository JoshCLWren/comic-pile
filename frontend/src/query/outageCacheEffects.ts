import type { QueryClient } from '@tanstack/react-query'
import { isTransientQueryFailure } from './outageRetryBudget'

/**
 * Outage cache effects (#7422). Moved out of the central cacheEffects.ts so
 * outage-recovery changes edit only this file; behaviour, keys and
 * invalidation scope are unchanged.
 */

/**
 * Refetch active queries that failed during a recognized backend outage.
 *
 * Called exactly once when a request succeeds again (including the single
 * outage probe or an auth recovery). Only queries that currently hold an error
 * result are touched, and TanStack stores one Query per distinct query key, so
 * the reader gets one request per failed key — never one per observer or one
 * per invalidation. In-flight fetches are left alone.
 *
 * @param client - The app QueryClient.
 */
export async function resumeQueriesAfterOutage(client: QueryClient): Promise<void> {
  await client.refetchQueries(
    {
      type: 'active',
      predicate: (query) => {
        if (query.state.status !== 'error') {
          return false
        }
        const error = query.state.error
        // Only refetch transient failures; deterministic 4xx, auth errors, and
        // canceled requests are left to the user or manual retry.
        return isTransientQueryFailure(error)
      },
    },
    { cancelRefetch: false },
  )
}
