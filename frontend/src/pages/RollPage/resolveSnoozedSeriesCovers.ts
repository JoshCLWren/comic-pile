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
 * Resolve art and title for the compact Roll snooze shelf without N+1 requests or a
 * whole-queue waterfall. Only accept non-invalidated, recent snapshots and
 * choose the newest projection when multiple views have cached a series.
 *
 * Uses the queue threads list as the authoritative source for snoozed series info.
 * The browser cookie holds snoozed thread ids; titles and covers come from the
 * queued series projection.
 */
export async function resolveSnoozedSeriesCovers(
  snoozedThreadIds: readonly number[],
  queryClient: QueryClient,
  listThreads: Pick<typeof threadsApi, 'list'> = threadsApi,
): Promise<Record<number, SnoozedSeriesInfo>> {
  const wantedIds = new Set(snoozedThreadIds)
  if (wantedIds.size === 0) return {}

  const now = Date.now()
  const byId = new Map<
    number,
    { info: SnoozedSeriesInfo; updatedAt: number }
  >()

  const applyThreads = (threads: ThreadListItem[], updatedAt: number | undefined) => {
    // Invalidated, expired and older projections must not override a
    // corrected mapping; one timestamp applies to each source batch.
    // Use updatedAt=0 as fresh (setQueryData without options), otherwise check freshness.
    const effectiveUpdatedAt = updatedAt ?? 0
    if (effectiveUpdatedAt > 0 && now - effectiveUpdatedAt > 60_000) return
    for (const thread of threads) {
      if (!wantedIds.has(thread.id)) continue
      const previous = byId.get(thread.id)
      if (previous && previous.updatedAt > effectiveUpdatedAt) continue
      byId.set(thread.id, {
        info: {
          title: thread.title,
          coverUrl: thread.series_cover_image_url ?? null,
        },
        updatedAt: effectiveUpdatedAt,
      })
    }
  }

  // Check planner data first (from threads list query)
  // Use getQueryData to check cache, fall back to state for timestamps
  const plannerData = queryClient.getQueryData<ThreadListItem[]>(queryKeys.thread.list())
  if (plannerData) {
    const state = queryClient.getQueryState(queryKeys.thread.list())
    // Process data if not invalidated OR if we just set it (no state means fresh)
    if (!state || !state.isInvalidated) {
      for (const thread of plannerData) {
        if (!wantedIds.has(thread.id)) continue
        byId.set(thread.id, {
          info: {
            title: thread.title,
            coverUrl: thread.series_cover_image_url ?? null,
          },
          updatedAt: state?.dataUpdatedAt ?? Date.now(),
        })
      }
    }
  }
  const queuePages = queryClient.getQueriesData<InfiniteData<ThreadListResponse>>({
    queryKey: queryKeys.queue.pages(),
  })
  for (const [key, pageData] of queuePages) {
    const state = queryClient.getQueryState<InfiniteData<ThreadListResponse>>(key)
    if (!state || state.isInvalidated) continue
    for (const page of pageData?.pages ?? []) {
      applyThreads(page.threads, state.dataUpdatedAt)
    }
  }
  if ([...wantedIds].some((id) => !byId.has(id))) {
    // Fetch exactly one page to resolve remaining snoozes, never all pages.
    const page = await listThreads.list({ page_size: 200 })
    applyThreads(page.threads, Date.now())
  }
  return Object.fromEntries([...byId].map(([id, value]) => [id, value.info]))
}