import type { components } from '../generated/openapi'
import { defaultHttpClient, type HttpClient } from './httpClient'
import { typedOperation } from './typedOperation'

type Schemas = components['schemas']

/** One ComicVine volume followed by a Reading List. */
export type ReadingListReleaseSource = Schemas['ReadingListReleaseSource']

/** A confirmed volume mapping available to follow for a Reading List. */
export type ReadingListReleaseCandidate = Schemas['ReadingListReleaseCandidate']

export type ReadingListReleaseCandidatesResponse =
  Schemas['ReadingListReleaseCandidatesResponse']

/** Follow state of one thread (#7406): follows belong to the thread. */
export type ThreadReleaseFollow = Schemas['ThreadReleaseFollow']

export type ReleaseSourceCreateRequest = Schemas['ReleaseSourceCreateRequest']

/**
 * Build the release-subscription service bound to an HTTP client.
 *
 * Every operation is inferred from the canonical v2 contract by method and
 * path, so no handwritten transport shape shadows the generated schema.
 *
 * @param client - HTTP transport used for every request.
 * @returns The release-subscription service bound to `client`.
 */
export function createReleaseSubscriptionsApi(client: HttpClient) {
  return {
    list: (listId: number) =>
      typedOperation(client, 'get', '/api/v2/releases/sources', {
        query: { list_id: listId },
      }),
    candidates: (listId: number) =>
      typedOperation(client, 'get', '/api/v2/releases/sources/candidates', {
        query: { list_id: listId },
      }),
    follow: (payload: ReleaseSourceCreateRequest) =>
      typedOperation(client, 'post', '/api/v2/releases/sources', { body: payload }),
    setEnabled: (sourceId: number, enabled: boolean) =>
      typedOperation(client, 'patch', '/api/v2/releases/sources/{source_id}', {
        path: { source_id: sourceId },
        body: { enabled },
      }),
    remove: (sourceId: number) =>
      typedOperation(client, 'delete', '/api/v2/releases/sources/{source_id}', {
        path: { source_id: sourceId },
      }),
    threadFollow: (threadId: number) =>
      typedOperation(client, 'get', '/api/v2/threads/{thread_id}/release-follow', {
        path: { thread_id: threadId },
      }),
    followThread: (threadId: number) =>
      typedOperation(client, 'put', '/api/v2/threads/{thread_id}/release-follow', {
        path: { thread_id: threadId },
      }),
    unfollowThread: (threadId: number) =>
      typedOperation(client, 'delete', '/api/v2/threads/{thread_id}/release-follow', {
        path: { thread_id: threadId },
      }),
    syncStatus: () => typedOperation(client, 'get', '/api/v2/releases/sync/status', {}),
    runSync: (asOf: string) =>
      typedOperation(client, 'post', '/api/v2/releases/sync/runs', {
        body: { as_of: asOf, refresh: true },
      }),
  }
}

export const releaseSubscriptionsApi = createReleaseSubscriptionsApi(defaultHttpClient())
