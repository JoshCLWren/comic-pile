import type { CreatorSummariesResponse } from '../services/creatorsApi'
import type { CreatorDetailResponse, CreatorIssueInsight } from '../services/api-creators'
import type { CreatorTeamChemistryResponse, CreatorTeamPair } from '../types'

type SummaryInput = {
  display_name: string
  average_rating: number | null
  ratings_count: number
  upcoming_count: number
  normalized_roles?: string[]
  read_unrated_count?: number
}

type CoverageInput = Partial<{
  ratings_complete: boolean
  upcoming_complete: boolean
  rated_issues_total: number
  rated_issues_with_creator_metadata: number
  read_unrated_complete: boolean
  read_unrated_issues_total: number
  read_unrated_issues_with_creator_metadata: number
  unread_issues_total: number
  unread_issues_with_creator_metadata: number
}>

/** Build one creator-summaries projection with explicit coverage defaults. */
export function summariesResponse(
  summaries: Record<string, SummaryInput>,
  coverage: CoverageInput = {},
): CreatorSummariesResponse {
  const normalized: CreatorSummariesResponse['summaries'] = {}
  for (const [key, value] of Object.entries(summaries)) {
    normalized[key] = {
      canonical_creator_key: key,
      display_name: value.display_name,
      normalized_roles: value.normalized_roles ?? [],
      average_rating: value.average_rating,
      ratings_count: value.ratings_count,
      read_unrated_count: value.read_unrated_count ?? 0,
      upcoming_count: value.upcoming_count,
    }
  }
  return {
    summaries: normalized,
    coverage: {
      rated_issues_total: 10,
      rated_issues_with_creator_metadata: coverage.ratings_complete === false ? 5 : 10,
      ratings_complete: coverage.ratings_complete ?? true,
      read_unrated_issues_total: 0,
      read_unrated_issues_with_creator_metadata: 0,
      read_unrated_complete: coverage.read_unrated_complete ?? true,
      unread_issues_total: 10,
      unread_issues_with_creator_metadata: coverage.upcoming_complete === false ? 5 : 10,
      upcoming_complete: coverage.upcoming_complete ?? true,
      ...coverage,
    },
  }
}

/** Build one fully typed creator-detail projection for the Roll examples. */
export function creatorDetailResponse({
  creatorKey = 'creator:800',
  displayName = 'Top Rated',
  averageRating = 4.5,
  ratingsCount = 4,
  readUnratedCount = 0,
  headlineRoles = ['writer'],
  highestRatedIssues = [],
}: {
  creatorKey?: string
  displayName?: string
  averageRating?: number | null
  ratingsCount?: number
  readUnratedCount?: number
  headlineRoles?: string[]
  highestRatedIssues?: CreatorIssueInsight[]
} = {}): CreatorDetailResponse {
  return {
    summary: {
      canonical_creator_key: creatorKey,
      display_name: displayName,
      normalized_roles: headlineRoles,
      average_rating: averageRating,
      ratings_count: ratingsCount,
      read_unrated_count: readUnratedCount,
      upcoming_count: 0,
    },
    coverage: {
      rated_issues_total: ratingsCount,
      rated_issues_with_creator_metadata: ratingsCount,
      ratings_complete: true,
      read_unrated_issues_total: readUnratedCount,
      read_unrated_issues_with_creator_metadata: readUnratedCount,
      read_unrated_complete: true,
      unread_issues_total: 0,
      unread_issues_with_creator_metadata: 0,
      upcoming_complete: true,
    },
    role_stats: [],
    series_groups: [],
    series_groups_total: 0,
    series_groups_complete: true,
    rated_issues: [],
    rated_population_scope: 'headline_roles_only',
    headline_roles: headlineRoles,
    read_unrated_issues: [],
    upcoming_issues: [],
    next_cursor: null,
    rating_distribution: null,
    insights: {
      min_series_sample: 3,
      series_sample_met: false,
      series_message: null,
      excluded_incomplete_series_count: 0,
      individual_issue_limit: 6,
      individual_issues_combined: true,
      strongest_series: null,
      weakest_series: null,
      most_rated_series: null,
      highest_rated_issues: highestRatedIssues,
      lowest_rated_issues: [],
    },
  }
}

/** Build one fully typed pair for the on-demand collaboration panel. */
export function teamPair({
  pairKey,
  firstKey,
  firstName,
  secondKey,
  secondName,
  sharedCount,
  sharedAverage,
}: {
  pairKey: string
  firstKey: string
  firstName: string
  secondKey: string
  secondName: string
  sharedCount: number
  sharedAverage: number | null
}): CreatorTeamPair {
  const member = (key: string, name: string): CreatorTeamPair['creators'][number] => ({
    canonical_creator_key: key,
    display_name: name,
    roles: ['writer'],
    baseline_rated_count: sharedCount,
    baseline_average_rating: sharedAverage,
    difference_from_baseline: null,
  })
  return {
    pair_key: pairKey,
    creators: [member(firstKey, firstName), member(secondKey, secondName)],
    shared_rated_issue_count: sharedCount,
    shared_average_rating: sharedAverage,
    shared_median_rating: sharedAverage,
    shared_rating_distribution: {},
    shared_series: [],
    shared_issue_refs: [],
    max_shared_issue_refs: 10,
  }
}

/** Build one team-chemistry response with the canonical minimum sample. */
export function teamChemistryResponse({
  pairs = [],
  minSharedTeamSample = 3,
}: {
  pairs?: CreatorTeamPair[]
  minSharedTeamSample?: number
} = {}): CreatorTeamChemistryResponse {
  return {
    pairs,
    pairs_total: pairs.length,
    min_shared_team_sample: minSharedTeamSample,
    max_ranked_pairs: 25,
    coverage: null,
  }
}
