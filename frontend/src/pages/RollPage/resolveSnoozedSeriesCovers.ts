import type { InfiniteData, QueryClient } from '@tanstack/react-query'
import { queryKeys } from '../../query/queryKeys'
import { threadsApi } from '../../services/api-threads'
import type { ThreadListItem, ThreadListResponse } from '../../types'

export interface SnoozedSeriesInfo {
  /** Series title for the snooze chip label. */
  title: string
  /** Series cover image URL for the chip thumbnail, or null when unavailable. */
  coverUrl: string | null
}

/**
 * Hard bound on the IDs sent in one exact-ID summary lookup. Matches the
 * browser snooze cookie bound (`MAX_ROLL_SNOOZES` in `services/api-roll`),
 * which keeps only the most recent 200 snoozed thread IDs.
 */
const MAX_SNOOZED_SERIES_LOOKUP = 200

/**
 * Resolve art and title for the compact Roll snooze shelf without N+1 requests or a
 * whole-queue waterfall. Only accept non-invalidated, recent snapshots and
 * choose the newest projection when multiple views have cached a series.
 *
 * Cached valid (non-invalidated) Queue/planner projections win. IDs still
 * missing after that — including IDs present only in an invalidated
 * projection — are resolved with exactly one bounded exact-ID summary read
 * (`POST /api/v2/threads:batchGet`, #6684) — never a full Queue page, so a
 * snoozed series beyond the first 200 rows still resolves and one cold
 * snooze costs one narrow request instead of a 200-thread scan.
 */
export async function resolveSnoozedSeriesCovers(
  snoozedThreadIds: readonly number[],
  queryClient: QueryClient,
  summariesApi: Pick<typeof threadsApi, 'batchGetSummaries'> = threadsApi,
): Promise<Record<number, SnoozedSeriesInfo>> {
  const wantedIds = new Set(snoozedThreadIds)
  if (wantedIds.size === 0) return {}

  const now = Date.now()
  const byId = new Map<
    number,
    { info: SnoozedSeriesInfo; updatedAt: number }
  >()

  // Check planner data first (from threads list query). TanStack Query keeps
  // the payload of an invalidated query cached, so an invalidated projection
  // is not authoritative: skip it here and let the exact-ID batch below (or a
  // still-valid Queue projection) supply the corrected cover (#6684).
  const plannerState = queryClient.getQueryState<ThreadListItem[]>(queryKeys.thread.list())
  if (plannerState && !plannerState.isInvalidated) {
    for (const thread of plannerState.data ?? []) {
      if (!wantedIds.has(thread.id)) continue
      byId.set(thread.id, {
        info: {
          title: thread.title,
          coverUrl: thread.series_cover_image_url ?? null,
        },
        updatedAt: now,
      })
    }
  }
  const queueQueries = queryClient
    .getQueryCache()
    .findAll({ queryKey: queryKeys.queue.pages() })
  for (const query of queueQueries) {
    if (query.state.isInvalidated) continue
    // SAFETY: every query under the Queue pages prefix caches an
    // InfiniteData<ThreadListResponse> (see `useQueueThreads`).
    const pageData = query.state.data as InfiniteData<ThreadListResponse> | undefined
    for (const page of pageData?.pages ?? []) {
      for (const thread of page.threads) {
        if (!wantedIds.has(thread.id)) continue
        const previous = byId.get(thread.id)
        if (previous) continue
        byId.set(thread.id, {
          info: {
            title: thread.title,
            coverUrl: thread.series_cover_image_url ?? null,
          },
          updatedAt: now,
        })
      }
    }
  }
  const missingIds = [...wantedIds].filter((id) => !byId.has(id))
  if (missingIds.length > 0) {
    // Exactly one narrow exact-ID batch for the IDs still missing, bounded
    // to the browser snooze limit (the most recent IDs win, matching the
    // cookie write bound). Unowned or missing IDs are omitted server-side.
    const { threads } = await summariesApi.batchGetSummaries(
      missingIds.slice(-MAX_SNOOZED_SERIES_LOOKUP),
    )
    for (const thread of threads) {
      if (!wantedIds.has(thread.id)) continue
      const previous = byId.get(thread.id)
      if (previous) continue
      byId.set(thread.id, {
        info: {
          title: thread.title,
          coverUrl: thread.series_cover_image_url ?? null,
        },
        updatedAt: Date.now(),
      })
    }
  }
  return Object.fromEntries([...byId].map(([id, value]) => [id, value.info]))
}
