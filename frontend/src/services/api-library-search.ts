import type { components, operations } from '../generated/openapi'
import { defaultHttpClient, type HttpClient } from './httpClient'
import { typedOperation } from './typedOperation'

type FacetsQuery = NonNullable<operations['facets']['parameters']['query']>
type SearchQuery = NonNullable<operations['search']['parameters']['query']>

/**
 * Typed adapter for the read-only ComicVine facet catalog and bounded
 * owned-library/Queue search (#5959). The operation contract owns the URL and
 * wire types; this service only gives the UI stable names for both reads.
 *
 * Neither call writes eligibility state: browsing filters are display-only.
 */
export function createLibrarySearchApi(client: HttpClient) {
  return {
    /** Distinct facet identities and viewer-visible tags, with owned counts. */
    facets: (query: FacetsQuery = {}) =>
      typedOperation(client, 'get', '/api/v2/library/facets', { query }),
    /** One bounded, owner-scoped page of library or Queue issues. */
    search: (query: SearchQuery = {}) =>
      typedOperation(client, 'get', '/api/v2/library/issueMatches', { query }),
  }
}

export const librarySearchApi = createLibrarySearchApi(defaultHttpClient())

export type LibraryFacetsResponse = components['schemas']['FacetsResponse']
export type LibrarySearchResponse = components['schemas']['LibrarySearchResponse']
