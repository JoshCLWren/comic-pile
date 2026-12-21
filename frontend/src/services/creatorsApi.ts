import { defaultHttpClient, type ApiRequestConfig, type HttpClient } from './httpClient'
import type { CreatorsSummariesResponse as NativeCreatorSummariesResponse } from '../generated/nativeV2Client'

const RECOVERY_CONFIG = { skipAuthRedirect: true }

export type CreatorSummariesResponse = NativeCreatorSummariesResponse
export type CreatorSummaryItem = CreatorSummariesResponse['summaries'][string]
export type CreatorSummaryCoverage = CreatorSummariesResponse['coverage']

/**
 * Build the creator-summaries service bound to an HTTP client.
 *
 * @param client - HTTP transport used for every request.
 * @returns The creator summaries API bound to `client`.
 */
export function createCreatorSummariesApi(client: HttpClient) {
  return {
    getSummaries: (keys: string[], config: ApiRequestConfig = {}) =>
      client.get<CreatorSummariesResponse>('/v2/creators/summaries', {
        params: { keys: keys.join(',') },
        ...RECOVERY_CONFIG,
        ...config,
      }),
  }
}

export const creatorsApi = createCreatorSummariesApi(defaultHttpClient())
