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
 * whole-queue waterfall. The browser cookie holds the snoozed thread ids; titles and
 * covers come from the cached planner threads list, then cached Queue pages, and at
 * most one bounded first-page lookup for anything still unresolved.
 */
export async function resolveSnoozedSeriesCovers(
  snoozedThreadIds: readonly number[],
  queryClient: QueryClient,
  listThreads: Pick<typeof threadsApi, 'list'> = threadsApi,
): Promise<Record<number, SnoozedSeriesInfo>> {
  const wantedIds = new Set(snoozedThreadIds)
  if (wantedIds.size === 0) return {}

  const byId = new Map<number, SnoozedSeriesInfo>()
  const applyThreads = (threads: readonly ThreadListItem[]) => {
    for (const thread of threads) {
      if (!wantedIds.has(thread.id) || byId.has(thread.id)) continue
      byId.set(thread.id, {
        title: thread.title,
        coverUrl: thread.series_cover_image_url ?? null,
      })
    }
  }

  // Cached planner threads list first, then every cached Queue page.
  const plannerData = queryClient.getQueryData<ThreadListItem[]>(queryKeys.thread.list())
  if (plannerData) applyThreads(plannerData)
  const queuePages = queryClient.getQueriesData<InfiniteData<ThreadListResponse>>({
    queryKey: queryKeys.queue.pages(),
  })
  for (const [, pageData] of queuePages) {
    for (const page of pageData?.pages ?? []) applyThreads(page.threads)
  }
  if ([...wantedIds].some((id) => !byId.has(id))) {
    // Fetch exactly one page to resolve remaining snoozes, never all pages.
    const page = await listThreads.list({ page_size: 200 })
    applyThreads(page.threads)
  }
  return Object.fromEntries(byId)
}
