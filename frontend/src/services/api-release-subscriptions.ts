import { defaultHttpClient, type HttpClient } from './httpClient'
import { typedOperation } from './typedOperation'

/** One ComicVine volume followed by a Reading List. */
export interface ReadingListReleaseSource {
  source_id: number
  /** Reading List that also receives released issues, when followed from a list. */
  list_id: number | null
  thread_id: number
  external_identity_id: number
  provider_volume_id: string
  provider_title: string | null
  provider_publisher: string | null
  provider_start_year: number | null
  provider_issue_count: number | null
  enabled: boolean
  last_synced_at: string | null
}

/** A confirmed volume mapping available to follow for a Reading List. */
export interface ReadingListReleaseCandidate {
  thread_id: number
  thread_title: string
  external_identity_id: number
  provider_volume_id: string
  provider_title: string | null
  provider_publisher: string | null
  provider_start_year: number | null
  provider_issue_count: number | null
  enableable: boolean
}

export interface ReadingListReleaseCandidatesResponse {
  candidates: ReadingListReleaseCandidate[]
}

/** Follow state of one thread (#7406): follows belong to the thread. */
export interface ThreadReleaseFollow {
  thread_id: number
  /** True when the thread has exactly one confirmed ComicVine series. */
  eligible: boolean
  following: boolean
  follow_id: number | null
  external_identity_id: number | null
  provider_volume_id: string | null
  provider_title: string | null
  provider_issue_count: number | null
  enabled: boolean
  append_list_id: number | null
  last_synced_at: string | null
}

export interface ReleaseSourceCreateRequest {
  list_id: number
  thread_id: number
  external_identity_id: number
}

/**
 * Build the release-subscription service bound to an HTTP client.
 *
 * @param client - HTTP transport used for every request.
 * @returns The release-subscription service bound to `client`.
 */
export function createReleaseSubscriptionsApi(client: HttpClient) {
  return {
    list: (listId: number) =>
      client.get<ReadingListReleaseSource[]>('/v2/releases/sources', {
        params: { list_id: String(listId) },
      }),
    candidates: (listId: number) =>
      client.get<ReadingListReleaseCandidatesResponse>('/v2/releases/sources/candidates', {
        params: { list_id: String(listId) },
      }),
    follow: (payload: ReleaseSourceCreateRequest) =>
      client.post<ReadingListReleaseSource>('/v2/releases/sources', payload),
    setEnabled: (sourceId: number, enabled: boolean) =>
      client.patch<ReadingListReleaseSource>(`/v2/releases/sources/${sourceId}`, { enabled }),
    remove: (sourceId: number) => client.delete<void>(`/v2/releases/sources/${sourceId}`),
    threadFollow: (threadId: number) =>
      client.get<ThreadReleaseFollow>(`/v2/threads/${threadId}/release-follow`),
    followThread: (threadId: number) =>
      client.put<ThreadReleaseFollow>(`/v2/threads/${threadId}/release-follow`),
    unfollowThread: (threadId: number) =>
      client.delete<void>(`/v2/threads/${threadId}/release-follow`),
    syncStatus: () => typedOperation(client, 'get', '/api/v2/releases/sync/status', {}),
    runSync: (asOf: string) =>
      typedOperation(client, 'post', '/api/v2/releases/sync/runs', {
        body: { as_of: asOf, refresh: true },
      }),
  }
}

export const releaseSubscriptionsApi = createReleaseSubscriptionsApi(defaultHttpClient())
