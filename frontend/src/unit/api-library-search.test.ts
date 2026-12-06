import { beforeEach, describe, expect, it, vi } from 'vitest'

import { createLibrarySearchApi } from '../services/api-library-search'
import { createHttpClientStub } from './httpClientStub'
import { librarySearchKeys } from '../query/librarySearchKeys'
import { hasLibraryFilters, useLibraryFacets } from '../hooks/useLibrarySearch'

const client = createHttpClientStub()
const api = createLibrarySearchApi(client)

beforeEach(() => {
  vi.clearAllMocks()
})

describe('librarySearchApi (issue #5959)', () => {
  it('reads facets and search through the generated native v2 client', async () => {
    client.get.mockResolvedValueOnce({ groups: [], query: null })
    client.get.mockResolvedValueOnce({ items: [], next_page_token: null, scope: 'queue' })

    await api.facets({ q: 'Hero', limit: 12 })
    await api.search({ scope: 'queue', character: '11,12', tag: '4', limit: 25 })

    expect(client.get).toHaveBeenNthCalledWith(1, '/v2/library/facets', {
      params: { q: 'Hero', limit: 12 },
    })
    expect(client.get).toHaveBeenNthCalledWith(2, '/v2/library/issueMatches', {
      params: { scope: 'queue', character: '11,12', tag: '4', limit: 25 },
    })
  })

  it('keeps canonical query keys independent of the continuation token', () => {
    const list = librarySearchKeys.list({ q: ' x ', scope: 'queue', character: '11' })
    const page = librarySearchKeys.page({
      q: 'x',
      scope: 'queue',
      character: '11',
      pageToken: 'token',
    })
    expect(list).toEqual([
      'library-search',
      'search',
      {
        q: 'x',
        scope: 'queue',
        tag: null,
        character: '11',
        team: null,
        creator: null,
        story_arc: null,
      },
    ])
    expect(page.slice(0, -1)).toEqual(list)
    expect(librarySearchKeys.facets('  Hero ')).toEqual([
      'library-search',
      'facets',
      { q: 'Hero' },
    ])
    expect(librarySearchKeys.facets(undefined)).toEqual([
      'library-search',
      'facets',
      { q: null },
    ])
    expect(librarySearchKeys.list({ scope: 'library' })).toEqual([
      'library-search',
      'search',
      {
        q: null,
        scope: 'library',
        tag: null,
        character: null,
        team: null,
        creator: null,
        story_arc: null,
      },
    ])
  })

  it('only enables search when a visible filter is active', () => {
    expect(hasLibraryFilters({ scope: 'queue' })).toBe(false)
    expect(hasLibraryFilters({ scope: 'queue', q: '  ' })).toBe(false)
    expect(hasLibraryFilters({ scope: 'queue', q: 'bat' })).toBe(true)
    expect(hasLibraryFilters({ scope: 'queue', tag: '1' })).toBe(true)
    expect(hasLibraryFilters({ scope: 'queue', character: '2' })).toBe(true)
    expect(hasLibraryFilters({ scope: 'queue', team: '3' })).toBe(true)
    expect(hasLibraryFilters({ scope: 'queue', creator: '4' })).toBe(true)
    expect(hasLibraryFilters({ scope: 'queue', story_arc: '7' })).toBe(true)
    expect(useLibraryFacets).toBeDefined()
  })
})
