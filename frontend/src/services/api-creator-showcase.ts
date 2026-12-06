import { defaultHttpClient, type HttpClient } from './httpClient'

/** One illustrated comic in an ambient creator scene (#6267). */
export interface ShowcaseIssue {
  issue_id: number
  thread_id: number
  series_title: string
  issue_number: string
  /** Exact stored provider CDN URL; display sizing is applied at render time. */
  cover_image_url: string
  /** Latest effective personal rating, present only in creator scenes. */
  rating: number | null
}

/** Creator feature or unranked mixed collection. */
export type ShowcaseSceneKind = 'creator' | 'collection'

/** One scene in the rotating, bounded ambient exhibition. */
export interface ShowcaseScene {
  kind: ShowcaseSceneKind
  creator_key: string | null
  creator_name: string | null
  /** Mean over the creator's whole rated population, not the shown covers. */
  average_rating: number | null
  /** Rated issues behind that mean, not the number of illustrated covers. */
  rated_sample_count: number | null
  sample_is_partial: boolean
  issues: ShowcaseIssue[]
}

export interface ShowcaseResponse {
  scenes: ShowcaseScene[]
  coverage_note: string | null
}

const RECOVERY_CONFIG = { skipAuthRedirect: true }

/**
 * Build the ambient showcase service bound to an HTTP client.
 *
 * The cache is the only source of scenes: one bounded GET per surface family,
 * no per-cover lookups and no polling. The API already applies canonical
 * creator analytics and reader ownership.
 */
export function createCreatorShowcaseApi(client: HttpClient) {
  return {
    get: (signal?: AbortSignal) => {
      if (signal) {
        return client.get<ShowcaseResponse>('/v2/creatorShowcase', {
          params: {},
          ...RECOVERY_CONFIG,
          signal,
        })
      }
      return client.get<ShowcaseResponse>('/v2/creatorShowcase', {
        params: {},
        ...RECOVERY_CONFIG,
      })
    },
  }
}

export type CreatorShowcaseApi = ReturnType<typeof createCreatorShowcaseApi>

export const creatorShowcaseApi = createCreatorShowcaseApi(defaultHttpClient())
