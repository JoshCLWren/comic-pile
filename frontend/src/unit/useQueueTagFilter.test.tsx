import { act, renderHook, waitFor } from '../test/renderWithQueryClient'
import type { PropsWithChildren } from 'react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { useQueueThreads } from '../hooks/useQueue'
import {
  MAX_QUEUE_TAG_FILTERS,
  QUEUE_TAG_LIMIT_MESSAGE,
  useQueueBrowseState,
} from '../pages/QueuePage/useQueueBrowseState'
import { threadsApi as realThreadsApi } from '../services/api-threads'
import { rollTagFiltersApi } from '../services/api-roll'

const listThreads = vi.fn<typeof realThreadsApi.list>()
const threadsApi: Pick<typeof realThreadsApi, 'list'> = { list: listThreads }

const TAGS_KEY = 'comic-pile:queue-browse-tags:7'

function createWrapper() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  return function Wrapper({ children }: PropsWithChildren) {
    return (
      <QueryClientProvider client={client}>
        <MemoryRouter>{children}</MemoryRouter>
      </QueryClientProvider>
    )
  }
}

beforeEach(() => {
  vi.clearAllMocks()
  sessionStorage.clear()
  listThreads.mockResolvedValue({ threads: [], next_page_token: null, active_count: 0 })
})

describe('useQueueThreads tag filter (#8277)', () => {
  it('sends the selected tag ids and resets pages when the selection changes', async () => {
    const wrapper = createWrapper()
    const { rerender } = renderHook(
      ({ tags }: { tags: number[] }) =>
        useQueueThreads('', 'position', threadsApi, 'all', tags),
      { wrapper, initialProps: { tags: [3] } },
    )

    await waitFor(() =>
      expect(listThreads).toHaveBeenCalledWith(
        expect.objectContaining({ tags: '3', sort: 'position', page_size: 50 }),
        undefined,
      ),
    )

    // The selection is part of the query key, so changing it fetches a fresh
    // first page instead of appending onto the previous selection's cursor.
    rerender({ tags: [3, 7] })
    await waitFor(() =>
      expect(listThreads).toHaveBeenCalledWith(
        expect.objectContaining({ tags: '3,7' }),
        undefined,
      ),
    )

    // Selection order does not change the canonical request form.
    rerender({ tags: [7, 3] })
    await waitFor(() =>
      expect(listThreads).toHaveBeenCalledWith(
        expect.objectContaining({ tags: '3,7' }),
        undefined,
      ),
    )

    rerender({ tags: [] })
    await waitFor(() =>
      expect(listThreads).toHaveBeenCalledWith(
        expect.not.objectContaining({ tags: expect.anything() }),
        undefined,
      ),
    )
  })

  it('omits the tags parameter for the unfiltered Queue', async () => {
    const wrapper = createWrapper()
    const { result } = renderHook(() => useQueueThreads(undefined, 'position', threadsApi), {
      wrapper,
    })

    await waitFor(() => expect(result.current.isPending).toBe(false))

    expect(listThreads).toHaveBeenCalledWith(
      expect.not.objectContaining({ tags: expect.anything() }),
      undefined,
    )
  })

  it('keeps the whole-queue count distinct from the filtered result count', async () => {
    listThreads.mockResolvedValue({
      threads: [],
      next_page_token: null,
      active_count: 9,
      filtered_count: 2,
    })
    const wrapper = createWrapper()
    const { result } = renderHook(() => useQueueThreads('', 'position', threadsApi, 'all', [4]), {
      wrapper,
    })

    await waitFor(() => expect(result.current.isPending).toBe(false))
    expect(result.current.activeCount).toBe(9)
    expect(result.current.filteredCount).toBe(2)
    expect(result.current.resultCountText).toBe('2 of 9 series')
  })
})

describe('useQueueBrowseState tag selection (#8277)', () => {
  it('defaults to no tag selection', () => {
    const { result } = renderHook(() => useQueueBrowseState(7))
    expect(result.current.tagIds).toEqual([])
    expect(result.current.isTagFiltering).toBe(false)
  })

  it('toggles tags and restores the selection after the Queue remounts', () => {
    const first = renderHook(() => useQueueBrowseState(7))
    act(() => {
      first.result.current.toggleTag(3)
      first.result.current.toggleTag(7)
    })
    expect(first.result.current.tagIds).toEqual([3, 7])
    expect(first.result.current.isTagFiltering).toBe(true)
    first.unmount()

    const second = renderHook(() => useQueueBrowseState(7))
    expect(second.result.current.tagIds).toEqual([3, 7])
  })

  it('removes a tag by toggling it again and clears the whole selection', () => {
    const { result } = renderHook(() => useQueueBrowseState(7))
    act(() => {
      result.current.toggleTag(3)
      result.current.toggleTag(7)
    })
    act(() => result.current.toggleTag(3))
    expect(result.current.tagIds).toEqual([7])
    act(() => result.current.clearTags())
    expect(result.current.tagIds).toEqual([])
    expect(result.current.isTagFiltering).toBe(false)
    expect(sessionStorage.getItem(TAGS_KEY)).toBe('[]')
  })

  it('keeps each reader\u2019s selection in their own account bucket', () => {
    const reader = renderHook(() => useQueueBrowseState(7))
    act(() => reader.result.current.toggleTag(3))
    reader.unmount()

    // A different reader on the same tab never restores the previous reader's
    // selection; the anonymous bucket stays separate from both.
    const other = renderHook(() => useQueueBrowseState(8))
    expect(other.result.current.tagIds).toEqual([])
    other.unmount()

    const anonymous = renderHook(() => useQueueBrowseState(null))
    expect(anonymous.result.current.tagIds).toEqual([])
    anonymous.unmount()

    const back = renderHook(() => useQueueBrowseState(7))
    expect(back.result.current.tagIds).toEqual([3])
  })

  it('switches buckets when the signed-in reader changes without a remount', () => {
    type ReaderProps = { userId: number | null }
    const initialProps: ReaderProps = { userId: 7 }
    const { result, rerender } = renderHook(
      ({ userId }: ReaderProps) => useQueueBrowseState(userId),
      { initialProps },
    )
    act(() => result.current.toggleTag(3))
    expect(result.current.tagIds).toEqual([3])

    rerender({ userId: 8 })
    expect(result.current.tagIds).toEqual([])

    rerender({ userId: 7 })
    expect(result.current.tagIds).toEqual([3])
  })

  it('ignores a malformed stored selection', () => {
    sessionStorage.setItem(TAGS_KEY, 'not json')
    const broken = renderHook(() => useQueueBrowseState(7))
    expect(broken.result.current.tagIds).toEqual([])
    broken.unmount()

    sessionStorage.setItem(TAGS_KEY, JSON.stringify(['3', -1, 0, 2.5, 7]))
    const mixed = renderHook(() => useQueueBrowseState(7))
    expect(mixed.result.current.tagIds).toEqual([7])
  })

  it('caps the selection at 20, ignores further adds and shows a reader-facing message', () => {
    const { result } = renderHook(() => useQueueBrowseState(7))
    act(() => {
      for (let id = 1; id <= MAX_QUEUE_TAG_FILTERS + 2; id += 1) {
        result.current.toggleTag(id)
      }
    })
    expect(result.current.tagIds).toEqual(
      Array.from({ length: MAX_QUEUE_TAG_FILTERS }, (_, index) => index + 1),
    )
    expect(result.current.tagLimitMessage).toBe(QUEUE_TAG_LIMIT_MESSAGE)
    expect(JSON.parse(sessionStorage.getItem(TAGS_KEY) ?? '[]')).toEqual(result.current.tagIds)

    // Removing one clears the message and leaves room for exactly one more tag.
    act(() => result.current.toggleTag(1))
    expect(result.current.tagIds).toHaveLength(MAX_QUEUE_TAG_FILTERS - 1)
    expect(result.current.tagLimitMessage).toBeNull()
    act(() => result.current.toggleTag(99))
    expect(result.current.tagIds).toContain(99)
    expect(result.current.tagIds).toHaveLength(MAX_QUEUE_TAG_FILTERS)
    expect(result.current.tagLimitMessage).toBeNull()

    // Clearing resets both selection and message.
    act(() => result.current.toggleTag(100))
    expect(result.current.tagLimitMessage).toBe(QUEUE_TAG_LIMIT_MESSAGE)
    act(() => result.current.clearTags())
    expect(result.current.tagIds).toEqual([])
    expect(result.current.tagLimitMessage).toBeNull()
  })

  it('sanitizes an already-stored oversized selection by truncating and rewriting storage', () => {
    const stored = [-1, ...Array.from({ length: MAX_QUEUE_TAG_FILTERS + 5 }, (_, i) => i + 1)]
    sessionStorage.setItem(TAGS_KEY, JSON.stringify(stored))
    const { result } = renderHook(() => useQueueBrowseState(7))
    const expected = Array.from({ length: MAX_QUEUE_TAG_FILTERS }, (_, i) => i + 1)
    expect(result.current.tagIds).toEqual(expected)
    expect(JSON.parse(sessionStorage.getItem(TAGS_KEY) ?? '[]')).toEqual(expected)

    // A reload restores exactly the sanitized selection, never the 400-causing one.
    const reloaded = renderHook(() => useQueueBrowseState(7))
    expect(reloaded.result.current.tagIds).toEqual(expected)
  })

  it('never reads or writes Roll\u2019s saved tag filters', async () => {
    const getRollFilters = vi.spyOn(rollTagFiltersApi, 'get')
    const saveRollFilters = vi.spyOn(rollTagFiltersApi, 'save')
    const { result } = renderHook(() => useQueueBrowseState(7))
    act(() => {
      result.current.toggleTag(3)
      result.current.clearTags()
    })

    expect(getRollFilters).not.toHaveBeenCalled()
    expect(saveRollFilters).not.toHaveBeenCalled()
    // The only key this feature writes is the reader-scoped queue bucket.
    const queueKeys = Object.keys(sessionStorage).filter((key) =>
      key.startsWith('comic-pile:queue-browse-tags'),
    )
    expect(queueKeys).toEqual([TAGS_KEY])
    vi.restoreAllMocks()
  })
})
