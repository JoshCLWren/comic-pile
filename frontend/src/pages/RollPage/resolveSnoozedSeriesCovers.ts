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

const MAX_SOURCE_AGE_MS = 60_000

/**
 * Resolve title and art for the compact Roll snooze shelf without N+1 requests or a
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
  const latestById = new Map<number, { info: SnoozedSeriesInfo; updatedAt: number }>()

  const applyThreads = (threads: ThreadListItem[], updatedAt: number) => {
    // Invalidated, expired and older projections must not override a
    // corrected mapping; one timestamp applies to each source batch.
    if (!updatedAt || now - updatedAt > MAX_SOURCE_AGE_MS) return
    for (const thread of threads) {
      if (!wantedIds.has(thread.id)) continue
      const previous = latestById.get(thread.id)
      if (previous && previous.updatedAt > updatedAt) continue
      latestById.set(thread.id, {
        info: {
          title: thread.title,
          coverUrl: thread.series_cover_image_url ?? null,
        },
        updatedAt,
      })
    }
  }

  // Planner data (threads list query).
  const plannerState = queryClient.getQueryState<ThreadListItem[]>(queryKeys.thread.list())
  if (plannerState?.data && !plannerState.isInvalidated) {
    applyThreads(plannerState.data, plannerState.dataUpdatedAt)
  }

  // Queue pages (infinite query).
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

  if ([...wantedIds].some((id) => !latestById.has(id))) {
    // Fetch exactly one page to resolve remaining snoozes, never all pages.
    const page = await listThreads.list({ page_size: 200 })
    applyThreads(page.threads, Date.now())
  }

  return Object.fromEntries([...latestById].map(([id, value]) => [id, value.info]))
}
