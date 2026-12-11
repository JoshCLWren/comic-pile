import { describe, expect, it } from 'vitest'
import { createHttpClientStub } from './httpClientStub'
import { useExplainableComicVineSearch } from '../hooks/useComicVineSearch'

const defaultRequest = {
  query: 'Test Series',
  threadId: 7,
  originIssueId: 42,
}

describe('useExplainableComicVineSearch', () => {
  it('posts the explainable search request to the v2 custom method', async () => {
    const client = createHttpClientStub()
    client.post.mockResolvedValueOnce({
      query: 'Test Series',
      candidates: [
        {
          comicvine_volume_id: 4050,
          volume_name: 'Test Volume',
          publisher: 'Test Publisher',
          start_year: 2010,
          score: 0.95,
          evidence: ['fuzzy title match 95%: Test Volume'],
        },
      ],
      total_available: 1,
      offset: 0,
      limit: 20,
      has_more: false,
      next_offset: null,
    })

    const hook = useExplainableComicVineSearch({
      query: 'Test Series',
      threadId: 7,
      originIssueId: 42,
    })

    await hook.prefetch()

    expect(client.post).toHaveBeenCalledTimes(1)
    expect(client.post).toHaveBeenCalledWith(
      '/v2/comicvine/explainable-search/series',
      expect.objectContaining({
        query: 'Test Series',
        limit: 20,
        offset: 0,
        thread_id: 7,
        origin_issue_id: 42,
      }),
    )
  })

  it('sends the scope mode untouched so queue and sibling previews keep their semantics', async () => {
    const client = createHttpClientStub()
    client.post.mockResolvedValueOnce({ candidates: [], query: 'Test Series', total_available: 0, offset: 0, limit: 20, has_more: false, next_offset: null })

    const hook = useExplainableComicVineSearch({
      ...defaultRequest,
      scope_mode: 'queue_thread_bootstrap' as const,
    })

    await hook.prefetch()

    expect(client.post).toHaveBeenCalledWith(
      '/v2/comicvine/explainable-search/series',
      expect.objectContaining({
        query: 'Test Series',
        thread_id: 7,
        origin_issue_id: 42,
      }),
    )
  })

  it('defaults threadId and originIssueId to undefined when not provided', async () => {
    const client = createHttpClientStub()
    client.post.mockResolvedValueOnce({ candidates: [], query: 'Test Series', total_available: 0, offset: 0, limit: 20, has_more: false, next_offset: null })

    const hook = useExplainableComicVineSearch({
      query: 'Test Series',
    })

    await hook.prefetch()

    expect(client.post).toHaveBeenCalledWith(
      '/v2/comicvine/explainable-search/series',
      expect.objectContaining({
        query: 'Test Series',
        limit: 20,
        offset: 0,
      }),
    )
  })

  it('respects the enabled flag when query is empty', async () => {
    const client = createHttpClientStub()
    const hook = useExplainableComicVineSearch({
      query: '',
      enabled: false,
    })

    expect(hook.prefetch).not.toBeCalled()
  })

  it('uses the correct query key structure', () => {
    const hook = useExplainableComicVineSearch({
      query: 'Test Series',
      threadId: 7,
      originIssueId: 42,
    })

    const key = hook.queryKey
    expect(key).toEqual(
      expect.arrayContaining([
        'comicvine',
        'series',
        'explainable-search',
        expect.stringMatching(/^test series$/i),
        expect.objectContaining({
          pageSize: 20,
          threadId: 7,
          originIssueId: 42,
        }),
      ]),
    )
  })
})
