import { QueryClient, QueryObserver, keepPreviousData, type InfiniteData } from '@tanstack/react-query'
import { describe, expect, it, vi } from 'vitest'
import { applyIssueCardMutation } from '../query/cacheEffects'
import { queryKeys } from '../query/queryKeys'

type Page = { rows: string[] }

const ratedRead = {
  die_after: null,
  final_rating: 4,
  issue: {
    issue_id: 12,
    thread_id: 3,
    issue_number: '12',
    status: 'read',
    read_at: '2026-08-03T10:00:00Z',
    rating: 4,
    has_confirmed_identity: false,
    mapping_state: 'none',
    comicvine_issue_id: null,
    cover_image_url: null,
    thread_title: 'Saga',
  },
  rating_event_created: true,
  read_event_created: true,
  replayed: false,
  thread: {
    thread_id: 3,
    issues_remaining: 3,
    status: 'active',
    last_rating: 4,
    reading_progress: '1/12',
    next_unread_issue_id: null,
  },
} satisfies Parameters<typeof applyIssueCardMutation>[1]

describe('Queue paging restart after a rated read (#7627)', () => {
  // A rating can reorder the Queue, so no pre-mutation cursor may be replayed
  // (#933). A blanked list unmounts every row, which closed an open drawer.
  it('keeps page one on screen and drops the later pages while it refetches', async () => {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const key = [...queryKeys.queue.pages(), 'default']
    client.setQueryData<InfiniteData<Page, string | null>>(key, {
      pages: [{ rows: ['first'] }, { rows: ['second'] }],
      pageParams: [null, 'before-the-write'],
    })
    const invalidate = vi.spyOn(client, 'invalidateQueries')
    const observer = new QueryObserver<InfiniteData<Page, string | null>>(client, {
      queryKey: key,
      queryFn: () => new Promise<never>(() => {}),
      staleTime: Infinity,
      placeholderData: keepPreviousData,
    })
    const stop = observer.subscribe(() => {})

    // The refetch never answers, so the mutation pass is left pending.
    void applyIssueCardMutation(client, ratedRead)

    await vi.waitFor(() => expect(observer.getCurrentResult().isFetching).toBe(true))
    expect(observer.getCurrentResult().data).toEqual({
      pages: [{ rows: ['first'] }],
      pageParams: [null],
    })
    expect(invalidate).toHaveBeenCalledWith({ queryKey: queryKeys.queue.pages() })
    expect(invalidate).toHaveBeenCalledWith({
      queryKey: queryKeys.queue.activeCount(),
      exact: true,
    })
    client.clear()
    stop()
  })
})
