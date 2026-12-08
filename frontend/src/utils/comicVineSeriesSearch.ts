import type { ComicVineSeriesResult } from '../services/api-comicvine'
import { formatIssueCount } from './formatIssueCount'

export interface SeriesPagination {
  offset: number
  limit: number
  hasMore: boolean
  nextOffset: number | null
}

export const SEARCH_PAGE_SIZE = 10

export const EMPTY_PAGINATION: SeriesPagination = {
  offset: 0,
  limit: SEARCH_PAGE_SIZE,
  hasMore: false,
  nextOffset: null,
}

export const SEARCH_ERROR_MESSAGE = 'Failed to search ComicVine. Please try again.'
export const ISSUES_ERROR_MESSAGE = 'Failed to load issues. Please try again.'

export function seriesMetaParts(series: ComicVineSeriesResult): string[] {
  return [
    series.publisher,
    series.start_year ? `${series.start_year}` : null,
    series.issue_count ? formatIssueCount(series.issue_count) : null,
  ].filter((part): part is string => part !== null)
}

export function stripParenthesizedYears(title: string): string {
  return title.replace(/\((\d{4}(-\d{4})?)\)/g, '').trim()
}

/**
 * Strips a trailing ` #<issue_number>` suffix from a series name.
 * CBL source entries sometimes include the issue number as part of
 * the series_name field (e.g., "Astonishing X-Men #1" instead of "Astonishing X-Men").
 * Returns the cleaned series name.
 */
export function stripIssueNumberSuffix(seriesName: string | null | undefined): string {
  const name = seriesName?.trim() ?? ''
  // Match " #123" at the end (space, hash, digits) - but not " #1" when it's part of a title
  // We need to be careful not to strip valid hashes in titles like "The Amazing Spider-Man #1"
  // The issue is when series_name is "Astonishing X-Men #1" where #1 is the issue number,
  // not part of the title. We strip it if it matches the pattern " #<digits>".
  return name.replace(/\s+#\d+$/, '').trim()
}

export function seriesMetaText(series: ComicVineSeriesResult): string {
  return seriesMetaParts(series).join(' · ')
}

export function seriesAccessibleName(series: ComicVineSeriesResult): string {
  const parts = seriesMetaParts(series)
  return parts.length > 0 ? `${series.name} - ${parts.join(', ')}` : series.name
}

export function isComicVineUrlLike(value: string): boolean {
  const trimmed = value.trim()
  return /^https?:\/\//i.test(trimmed) || trimmed.includes('://')
}

export function mergeSeriesResults(
  previous: ComicVineSeriesResult[],
  incoming: ComicVineSeriesResult[],
): ComicVineSeriesResult[] {
  const seen = new Set(previous.map((series) => series.comicvine_volume_id))
  const merged = previous.slice()
  for (const series of incoming) {
    if (!seen.has(series.comicvine_volume_id)) {
      seen.add(series.comicvine_volume_id)
      merged.push(series)
    }
  }
  return merged
}

export function paginationFromResponse(response: {
  offset: number
  limit: number
  has_more: boolean
  next_offset: number | null
}): SeriesPagination {
  return {
    offset: response.offset,
    limit: response.limit,
    hasMore: response.has_more,
    nextOffset: response.next_offset,
  }
}
