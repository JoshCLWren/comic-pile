import {
  createNativeV2Client,
  type LibraryFacetsRequest,
  type LibraryFacetsResponse as FacetsWire,
  type LibrarySearchRequest,
  type LibrarySearchResponse as SearchWire,
} from '../generated/nativeV2Client'
import { defaultHttpClient, type HttpClient } from './httpClient'

/**
 * Typed adapter for the read-only ComicVine facet catalog and bounded
 * owned-library/Queue search (#5959). The generated client owns the URL and
 * wire contract; this service only gives the UI stable names for both reads.
 *
 * Neither call writes eligibility state: browsing filters are display-only.
 */
export function createLibrarySearchApi(client: HttpClient) {
  const nativeV2 = createNativeV2Client(client)

  return {
    /** Distinct facet identities and viewer-visible tags, with owned counts. */
    facets: async (
      query: LibraryFacetsRequest['query'] = {},
    ): Promise<LibraryFacetsResponse> => nativeV2.libraryFacets({ query }),
    /** One bounded, owner-scoped page of library or Queue issues. */
    search: async (
      query: LibrarySearchRequest['query'] = {},
    ): Promise<LibrarySearchResponse> => nativeV2.librarySearch({ query }),
  }
}

export const librarySearchApi = createLibrarySearchApi(defaultHttpClient())

export type LibraryFacetsResponse = LibraryFacetsResponse
export type LibrarySearchResponse = LibrarySearchResponse
