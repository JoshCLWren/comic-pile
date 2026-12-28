import { defaultHttpClient, type ApiRequestConfig, type HttpClient } from './httpClient'
import { readerLocalTimeZone } from './api-reader-stats'
import type {
  CreatorsListResponse as NativeCreatorsListResponse,
  CreatorsDetailResponse as NativeCreatorDetailResponse,
  CreatorsSeriesIssuesResponse as NativeCreatorSeriesIssuesResponse,
} from '../generated/nativeV2Client'

const RECOVERY_CONFIG = { skipAuthRedirect: true }

// Resolve response types through the generated v2 operations, not component
// names that can collide with frozen legacy schemas during contract merging.
export type CreatorDetailResponse = NativeCreatorDetailResponse
export type CreatorListResponse = NativeCreatorsListResponse
export type CreatorSeriesIssueListResponse = NativeCreatorSeriesIssuesResponse

/** Headline personal summary for one stable creator identity (issue #2028). */
export type CreatorSummaryItem = CreatorDetailResponse['summary']

/** Library-wide metadata coverage state distinguishing complete from lower-bound stats. */
export type CreatorSummaryCoverage = CreatorDetailResponse['coverage']

export type CreatorRoleStat = CreatorDetailResponse['role_stats'][number]

export type CreatorIssueRow = CreatorDetailResponse['rated_issues'][number]

/** One half-star bucket in a creator's rating distribution (issue #3087). */
export type CreatorRatingBucket = CreatorRatingDistribution['buckets'][number]

/** Rating distribution, median, range, mean, and sample strength (issue #3087). */
export type CreatorRatingDistribution = NonNullable<CreatorDetailResponse['rating_distribution']>

/** Series/run-level aggregate of one creator's attributed rated work (issue #3099). */
export type CreatorSeriesGroup = CreatorDetailResponse['series_groups'][number]

/** One individual issue extreme behind a creator highlight (issue #3092). */
export type CreatorIssueInsight = CreatorInsights['highest_rated_issues'][number]

/** One series/run extreme backed by a minimum rated-issue sample (issue #3092). */
export type CreatorSeriesInsight = NonNullable<CreatorInsights['strongest_series']>

/** Evidence-backed strongest/weakest/most-read highlights (issue #3092). */
export type CreatorInsights = NonNullable<CreatorDetailResponse['insights']>

export interface CreatorDetailPageParams {
  limit?: number
  cursor?: string
  offset?: number
}

/** One row in the bounded creator discovery collection (issue #2775). */
export type CreatorListItem = CreatorListResponse['items'][number]

export interface CreatorListParams {
  search?: string
  sort?: 'name' | 'ratings_count' | 'average_rating'
  limit?: number
  cursor?: string
  offset?: number
  min_ratings?: number
}

/** One rated issue sample in a creator showcase scene (#6513/#6514). */
export interface CreatorShowcaseIssue {
  issue_id: number
  issue_number: string
  thread_id: number
  thread_title: string
  /** Omitted by the server when the issue is unrated. */
  effective_rating?: number | null
  cover_url: string | null
}

/** A ranked creator scene with bounded sampled issues (#6513/#6514). */
export interface CreatorShowcaseScene {
  canonical_creator_key: string
  display_name: string
  /** Full-population mean of the qualifying rated population (#7223). */
  average_rating: number | null
  /** Size of the full qualifying population, not the displayed cover count. */
  ratings_count: number
  /**
   * Normalized credit roles over the full qualifying population, stable
   * order and deduplicated (#7223). Never inferred from names or biographies.
   */
  credited_roles: string[]
  coverage: CreatorSummaryCoverage
  issues: CreatorShowcaseIssue[]
}

/** Unranked mixed-collection fallback when no ranked scene applies. */
export interface CreatorShowcaseFallback {
  issues: CreatorShowcaseIssue[]
}

/** Bounded creator showcase projection (`GET /api/v2/creators/showcase`). */
export interface CreatorShowcaseResponse {
  scenes: CreatorShowcaseScene[]
  fallback: CreatorShowcaseFallback
  /** Seed of this page's shuffled creator order (#6867). */
  seed?: number
  /** Cursor for the next page of the same exhibition; null once exhausted. */
  next_page_token?: string | null
}

/** One page request of the seeded showcase traversal (#6867). */
export interface CreatorShowcasePageParams {
  seed?: number
  pageToken?: string
}

/**
 * Build the creator service bound to an HTTP client.
 *
 * @param client - HTTP transport used for every creator request.
 * @returns The creator API bound to `client`.
 */
export function createCreatorsApi(client: HttpClient) {
  return {
    getDetail: (creatorKey: string, params: CreatorDetailPageParams = {}) => {
      const queryParams: Record<string, string | number> = {}
      if (params.limit !== undefined) {
        queryParams.limit = params.limit
      }
      if (params.cursor !== undefined) {
        queryParams.cursor = params.cursor
      }
      if (params.offset !== undefined && params.offset > 0) {
        queryParams.offset = params.offset
      }
      return client.get<CreatorDetailResponse>(
        `/v2/creators/${encodeURIComponent(creatorKey)}`,
        { params: queryParams, ...RECOVERY_CONFIG },
      )
    },

    getSeriesIssues: (
      creatorKey: string,
      seriesKey: string,
      params: CreatorDetailPageParams = {},
    ) => {
      const queryParams: Record<string, string | number> = {}
      if (params.limit !== undefined) {
        queryParams.limit = params.limit
      }
      if (params.cursor !== undefined) {
        queryParams.cursor = params.cursor
      }
      if (params.offset !== undefined && params.offset > 0) {
        queryParams.offset = params.offset
      }
      return client.get<CreatorSeriesIssueListResponse>(
        `/v2/creators/${encodeURIComponent(creatorKey)}/series/${encodeURIComponent(seriesKey)}/issues`,
        { params: queryParams, ...RECOVERY_CONFIG },
      )
    },

    getList: (params: CreatorListParams = {}, { signal }: { signal?: AbortSignal } = {}) => {
      const queryParams: Record<string, string | number> = {}
      const search = params.search?.trim()
      if (search) {
        queryParams.search = search
      }
      if (params.sort !== undefined) {
        queryParams.sort = params.sort
      }
      if (params.limit !== undefined) {
        queryParams.limit = params.limit
      }
      if (params.cursor !== undefined) {
        queryParams.cursor = params.cursor
      }
      if (params.offset !== undefined && params.offset > 0) {
        queryParams.offset = params.offset
      }
      if (params.min_ratings !== undefined && params.min_ratings > 0) {
        queryParams.min_ratings = params.min_ratings
      }
      const config: ApiRequestConfig = { params: queryParams, ...RECOVERY_CONFIG }
      if (signal) {
        config.signal = signal
      }
      return client.get<CreatorListResponse>('/v2/creators', config)
    },

    /**
     * One bounded page of the creator showcase. With no params the server
     * starts a new exhibition and picks its seed; `pageToken` continues one.
     */
    getShowcase: (params: CreatorShowcasePageParams = {}, { signal }: { signal?: AbortSignal } = {}) => {
      const queryParams: Record<string, string | number> = {}
      if (params.seed !== undefined) {
        queryParams.seed = params.seed
      }
      if (params.pageToken) {
        queryParams.page_token = params.pageToken
      }
      const config: ApiRequestConfig = {
        ...RECOVERY_CONFIG,
        // The server seeds the day and sizes max-age from the reader's local
        // day. A header keeps the documented showcase operation unchanged,
        // like the CSRF header.
        headers: { 'X-Reader-Timezone': readerLocalTimeZone() },
      }
      if (Object.keys(queryParams).length > 0) {
        config.params = queryParams
      }
      if (signal) {
        config.signal = signal
      }
      return client.get<CreatorShowcaseResponse>('/v2/creators/showcase', config)
    },
  }
}

export const creatorsApi = createCreatorsApi(defaultHttpClient())
