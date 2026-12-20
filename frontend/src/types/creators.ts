/* Creator comparison, team, discovery and drilldown types (#7424). */

/**
 * Creator comparison types (issue #3091)
 */
export interface CreatorComparisonRoleStat {
  role: string
  issue_count: number
  rated_issue_count: number
  average_rating: number | null
}

export interface CreatorComparisonSeriesAggregate {
  thread_id: number
  thread_title: string
  issue_count: number
  rated_issue_count: number
  average_rating: number
}

export interface CreatorComparisonIssueRef {
  issue_id: number
  thread_id: number
  thread_title: string
  issue_number: string
  status: string
}

export interface CreatorComparisonItem {
  canonical_creator_key: string
  display_name: string
  normalized_roles: string[]
  average_rating: number | null
  median_rating: number | null
  ratings_count: number
  rating_distribution: Record<string, number>
  top_rating_rate: number | null
  role_stats: CreatorComparisonRoleStat[]
  strongest_series: CreatorComparisonSeriesAggregate[]
  min_rated_issues_per_series: number
  unread_upcoming_count: number
  read_unrated_count: number
  unread_issue_refs: CreatorComparisonIssueRef[]
  read_unrated_issue_refs: CreatorComparisonIssueRef[]
  max_issue_refs_per_group: number
  insufficient_data: boolean
}

export interface CreatorComparisonCoverage {
  rated_issues_total: number
  rated_issues_with_creator_metadata: number
  ratings_complete: boolean
  read_unrated_issues_total: number
  read_unrated_issues_with_creator_metadata: number
  read_unrated_complete: boolean
  unread_issues_total: number
  unread_issues_with_creator_metadata: number
  upcoming_complete: boolean
}

export interface CreatorComparisonResponse {
  comparisons: Record<string, CreatorComparisonItem>
  coverage: CreatorComparisonCoverage
  insufficient_data_keys: string[]
}

/**
 * Creator team-chemistry types (issue #3094)
 *
 * All metrics are descriptive personal-reading data; the API carries baseline
 * context next to every shared average so the UI never implies causation or
 * statistical significance.
 */
export interface CreatorTeamCoverage {
  rated_issues_total: number
  rated_issues_with_creator_metadata: number
  ratings_complete: boolean
}

export interface CreatorTeamMember {
  canonical_creator_key: string
  display_name: string
  roles: string[]
  baseline_rated_count: number
  baseline_average_rating: number | null
  difference_from_baseline: number | null
}

export interface CreatorTeamIssueRef {
  issue_id: number
  thread_id: number
  thread_title: string
  issue_number: string
  effective_rating: number | null
  status: string
}

export interface CreatorTeamSeriesRef {
  thread_id: number
  thread_title: string
  shared_issue_count: number
}

export interface CreatorTeamPair {
  pair_key: string
  creators: CreatorTeamMember[]
  shared_rated_issue_count: number
  shared_average_rating: number | null
  shared_median_rating: number | null
  shared_rating_distribution: Record<string, number>
  shared_series: CreatorTeamSeriesRef[]
  shared_issue_refs: CreatorTeamIssueRef[]
  max_shared_issue_refs: number
}

export interface CreatorTeamChemistryResponse {
  pairs: CreatorTeamPair[]
  pairs_total: number
  min_shared_team_sample: number
  max_ranked_pairs: number
  coverage: CreatorTeamCoverage | null
}

/**
 * Explainable personal taste-discovery types (issue #3093)
 *
 * Every view is deterministic personal analytics derived from the user's own
 * latest effective ratings and confirmed creator credits. Each entry carries
 * the supporting metrics plus the exact rules that qualified it, so the UI can
 * always explain why a creator appeared. Nothing here implies causal or
 * statistically significant effects.
 */
export type CreatorDiscoveryMode =
  | 'consistently_loved'
  | 'polarizing'
  | 'most_read'
  | 'highest_top_rating_rate'
  | 'great_average_small_sample'
  | 'loved_with_unread'
  | 'moved_over_time'

/** One deterministic rule that qualified a creator, with its observed value. */
export interface CreatorDiscoveryReason {
  metric: string
  label: string
  value: number
  threshold: number
  comparison: 'gte' | 'lte' | 'gt' | 'lt'
}

/** One canonical creator inside a discovery view with supporting metrics. */
export interface CreatorDiscoveryEntry {
  canonical_creator_key: string
  display_name: string
  normalized_roles: string[]
  rated_issue_count: number
  average_rating: number | null
  median_rating: number | null
  rating_stddev: number | null
  rating_spread: number | null
  min_rating: number | null
  max_rating: number | null
  top_rating_rate: number | null
  top_rating_count: number
  unread_issue_count: number
  read_unrated_issue_count: number
  trend_direction: string | null
  earlier_average_rating: number | null
  recent_average_rating: number | null
  trend_delta: number | null
  trend_sample_count: number
  reasons: CreatorDiscoveryReason[]
}

/** One bounded discovery view and its qualifying creators. */
export interface CreatorDiscoveryView {
  mode: CreatorDiscoveryMode
  title: string
  description: string
  min_sample: number
  total: number
  truncated: boolean
  max_entries: number
  entries: CreatorDiscoveryEntry[]
}

/** Explicit metadata-coverage state for the discovery aggregation. */
export interface CreatorDiscoveryCoverage {
  rated_issues_total: number
  rated_issues_with_creator_metadata: number
  ratings_complete: boolean
}

/** Response body for the bounded personal taste-discovery endpoint. */
export interface CreatorDiscoveryResponse {
  views: CreatorDiscoveryView[]
  coverage: CreatorDiscoveryCoverage
  minimum_reliable_sample: number
  max_entries_per_view: number
}

/**
 * Creator metric drilldown types (issue #3176)
 */
export interface CreatorMetricCalculation {
  formula: string
  numerator: string
  denominator: string | null
  percentage: string | null
}

export interface CreatorMetricIssue {
  issue_id: number
  thread_id: number
  thread_title: string
  issue_number: string
  status: string
  effective_rating: number | null
  effective_rating_source: string | null
  effective_rating_timestamp: string | null
  creator_roles: string[]
  exclusion_reason: string | null
  missing_rating_cause?: string | null
}

export interface CreatorMetricDrilldown {
  metric_type: string
  creator_key: string
  calculation: CreatorMetricCalculation
  total_count: number
  included_issues: CreatorMetricIssue[]
  excluded_issues: CreatorMetricIssue[]
  pagination: {
    page: number
    page_size: number
    next_page_token: number | string | null
    total_pages: number
  }
}

export interface CreatorRatingDistributionDrilldown extends CreatorMetricDrilldown {
  rating_value: string
  bucket_count: number
  bucket_percentage: number
}

export interface CreatorRoleDrilldown extends CreatorMetricDrilldown {
  role: string
  role_issue_count: number
  role_rated_issue_count: number
  role_average_rating: number | null
}

export interface CreatorSeriesDrilldown extends CreatorMetricDrilldown {
  series_id: number
  series_title: string
  series_issue_count: number
  series_rated_issue_count: number
  series_average_rating: number | null
}
