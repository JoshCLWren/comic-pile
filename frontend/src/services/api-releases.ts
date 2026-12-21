import type { components } from '../generated/openapi'
import { defaultHttpClient, type HttpClient } from './httpClient'
import { typedOperation } from './typedOperation'

export type Release = components['schemas']['PublicReleaseResponse']
export type ReleaseListResponse = components['schemas']['ReleaseListResponse']

/**
 * Build the public release service bound to an HTTP client.
 *
 * @param client - HTTP transport used for every release request.
 * @returns The releases API bound to `client`.
 */
export function createReleasesApi(client: HttpClient) {
  return {
    list: (limit = 20, cursor: string | null = null): Promise<ReleaseListResponse> =>
      typedOperation(client, 'get', '/api/v2/releases', {
        query: cursor === null ? { limit } : { limit, cursor },
      }),
  }
}

export const releasesApi = createReleasesApi(defaultHttpClient())
