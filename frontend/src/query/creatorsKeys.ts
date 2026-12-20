/* creators query keys (#6897): kept beside queryKeys.ts so creators changes edit only this file. */

export const creatorsKeys = {
  all: ['creators'] as const,
  /**
   * Canonical bounded personal creator discovery key (issue #2774). The
   * pagination cursor lives in `pageParam`, not the key, so every page of
   * one browse selection shares the stable prefix. `search` is normalized to
   * a trimmed value (or `undefined` when empty) so the key stays canonical.
   */
  list: (params: { search?: string; sort?: 'name' | 'ratings_count' | 'average_rating'; limit?: number; minRatings?: number }) =>
    ['creators', 'list', params] as const,
  /**
   * Auth-scoped creator showcase projection (#6513/#6514). Cleared on account
   * switch with the rest of the session cache; fetched once per visit.
   */
  showcase: () => ['creators', 'showcase'] as const,
  /** A later page of the current showcase exhibition, by its cursor (#6869). */
  showcasePage: (pageToken: string) => ['creators', 'showcase', 'page', pageToken] as const,
  summaries: (keys: string[]) =>
    ['creators', 'summaries', [...keys].sort()] as const,
  /**
   * Prefix of every creator-summaries query. Roll cancels the family when a
   * roll starts so a slow summaries read never overlaps the offer (#7491).
   */
  summariesAll: () => ['creators', 'summaries'] as const,
  /**
   * Canonical bounded personal creator comparison key (issue #3091).
   * Comparison is limited to 2-4 creators. Keys are sorted for stability.
   */
  compare: (keys: string[]) =>
    ['creators', 'compare', [...keys].sort()] as const,
  /**
   * Canonical bounded creator-team chemistry key (issue #3094). The
   * aggregation covers the authenticated user's whole library, so the key
   * carries no parameters beyond the domain prefix.
   */
  teamChemistry: () => ['creators', 'team-chemistry'] as const,
  /**
   * Canonical bounded personal taste-discovery key (issue #3093). The
   * aggregation covers the authenticated user's whole library, so the key
   * carries no parameters beyond the domain prefix.
   */
  discoveries: () => ['creators', 'discoveries'] as const,
  /**
   * Canonical creator metric drilldown key (issue #3176).
   * Supports different metric types with optional parameters for role, rating value, series, and pagination.
   */
  metric: (
    creatorKey: string,
    metricType: string,
    params?: {
      role?: string
      ratingValue?: string
      seriesKey?: string
      page?: number
      pageSize?: number
    }
  ) => {
    const normalizedParams: Record<string, string | number | undefined> = params ? { ...params } : {}
    // Remove undefined values to keep the key canonical
    Object.keys(normalizedParams).forEach(key => {
      if (normalizedParams[key] === undefined) {
        delete normalizedParams[key]
      }
    })
    return ['creators', 'metric', creatorKey, metricType, normalizedParams] as const
  },
  /**
   * Canonical creator rating distribution drilldown key (issue #3176).
   */
  ratingDistribution: (
    creatorKey: string,
    ratingValue: string,
    params?: { page?: number; pageSize?: number }
  ) => {
    const normalizedParams: Record<string, number | undefined> = params ? { ...params } : {}
    Object.keys(normalizedParams).forEach(key => {
      if (normalizedParams[key] === undefined) {
        delete normalizedParams[key]
      }
    })
    return ['creators', 'ratingDistribution', creatorKey, ratingValue, normalizedParams] as const
  },
  /**
   * Canonical creator role drilldown key (issue #3176).
   */
  roleStats: (
    creatorKey: string,
    role: string,
    params?: { page?: number; pageSize?: number }
  ) => {
    const normalizedParams: Record<string, number | undefined> = params ? { ...params } : {}
    Object.keys(normalizedParams).forEach(key => {
      if (normalizedParams[key] === undefined) {
        delete normalizedParams[key]
      }
    })
    return ['creators', 'roleStats', creatorKey, role, normalizedParams] as const
  },
  /**
   * Canonical creator series drilldown key (issue #3176).
   */
  seriesStats: (
    creatorKey: string,
    seriesKey: string,
    params?: { page?: number; pageSize?: number }
  ) => {
    const normalizedParams: Record<string, number | undefined> = params ? { ...params } : {}
    Object.keys(normalizedParams).forEach(key => {
      if (normalizedParams[key] === undefined) {
        delete normalizedParams[key]
      }
    })
    return ['creators', 'seriesStats', creatorKey, seriesKey, normalizedParams] as const
  },
  /**
   * Canonical creator series issue drill-down key (issue #3579). The
   * drill-down is reactive only while its group is expanded.
   */
  seriesIssues: (creatorKey: string, seriesKey: string) =>
    ['creators', 'seriesIssues', creatorKey, seriesKey] as const,
}

/* creator query keys (singular domain, distinct from creators) */

export const creatorKeys = {
  all: ['creator'] as const,
  /**
   * Canonical bounded creator detail key. The pagination cursor lives in
   * `pageParam`, not the key, so every page of one creator shares the
   * stable prefix and `limit` changes become a distinct query.
   */
  detail: (creatorKey: string, { limit }: { limit: number }) =>
    ['creator', 'detail', creatorKey, { limit }] as const,
}