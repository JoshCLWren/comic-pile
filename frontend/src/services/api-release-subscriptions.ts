import { defaultHttpClient, type HttpClient } from './httpClient'

/** One ComicVine volume followed by a Reading List. */
export interface ReadingListReleaseSource {
  source_id: number
  list_id: number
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

export interface ReleaseSourceCreateRequest {
  list_id: number
  thread_id: number
  external_identity_id: number
}

export interface ReleaseSyncStatusSource {
  id: number
  reading_list_id: number | null
  thread_id: number
  external_identity_id: number
  provider_volume_id: string
  enabled: boolean
  last_synced_at: string | null
}

export interface ReleaseSyncStatus {
  total_sources: number
  enabled_sources: number
  sources: ReleaseSyncStatusSource[]
}

export interface ReleaseSyncReport {
  total_sources: number
  enabled_sources: number
  created_issues: number
  reused_issues: number
  failed_sources: number
}

export interface ReleaseSyncResponse {
  success: boolean
  message: string
  result: ReleaseSyncReport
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
    syncStatus: () => client.get<ReleaseSyncStatus>('/v2/releases/sync/status'),
    runSync: (asOf: string) =>
      client.post<ReleaseSyncResponse>('/v2/releases/sync/runs', { as_of: asOf, refresh: true }),
  }
}

export const releaseSubscriptionsApi = createReleaseSubscriptionsApi(defaultHttpClient())
