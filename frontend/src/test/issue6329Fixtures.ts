/**
 * Network and artwork fixtures for the #6329 creator-cover aspect-ratio
 * browser spec. Everything is local: the artwork is generated as raster PNG
 * data URLs and the API payloads are inline, so the spec never depends on the
 * ComicVine provider being reachable or on live reader data.
 */
import { hexToRgb, pngDataUrl } from './pngFixture'

export type Ratio = 'portrait' | 'tall' | 'wide'

/**
 * How a spec run mutates the base fixture payload.
 *
 * - `partialNotes` renders the incomplete-coverage notices and long cover/series
 *   copy, so the summary column grows taller than the artwork. This is the
 *   condition the report describes, and the strip must ignore it.
 * - `brokenCover` points the tall cover at an unreachable URL so the
 *   missing-cover fallback is exercised.
 */
export interface FixtureOptions {
  partialNotes: boolean
  brokenCover: boolean
}

/** Deterministic local artwork. No provider request is ever made. */
const ARTWORK: Record<Ratio, { width: number; height: number; color: string }> = {
  portrait: { width: 120, height: 180, color: '#1F7A8C' },
  tall: { width: 90, height: 300, color: '#8C2F39' },
  wide: { width: 320, height: 140, color: '#2F5D8C' },
}

/**
 * Raster fixtures, built here rather than checked in. A real PNG is required
 * for the pixel probes to be decisive: an SVG keeps its own
 * `preserveAspectRatio`, so it re-centres its artwork inside the viewport and
 * still hides an `object-fit: fill` host, which is the distortion this issue
 * reports.
 */
function coverDataUrl(ratio: Ratio): string {
  return pngDataUrl(hexToRgb(ARTWORK[ratio].color), ARTWORK[ratio].width, ARTWORK[ratio].height)
}

export { ARTWORK, coverDataUrl }

/** An unreachable cover URL: the image fails and the fallback must appear. */
export const BROKEN_COVER = '/covers/unreachable-cover-art.png'

/** Which issue card each summary slot renders, in strip order. */
export const STRIP_ISSUES: Array<{ issueId: number; title: string; number: string; ratio: Ratio }> = [
  { issueId: 11, title: 'Wolverine', number: '1', ratio: 'portrait' },
  { issueId: 14, title: 'B.P.R.D.', number: '4', ratio: 'tall' },
  { issueId: 13, title: 'Hellboy', number: '3', ratio: 'wide' },
]

const COVERAGE = {
  rated_issues_total: 1,
  rated_issues_with_creator_metadata: 1,
  ratings_complete: true,
  read_unrated_issues_total: 1,
  read_unrated_issues_with_creator_metadata: 1,
  read_unrated_complete: true,
  unread_issues_total: 1,
  unread_issues_with_creator_metadata: 1,
  upcoming_complete: true,
}

/** Creator detail payload; `partialNotes` makes the summary column tall. */
export function creatorPayload(partialNotes: boolean) {
  const coverage = partialNotes
    ? {
        ...COVERAGE,
        ratings_complete: false,
        read_unrated_complete: false,
        upcoming_complete: false,
      }
    : COVERAGE

  return {
    summary: {
      canonical_creator_key: 'creator:2037',
      display_name: partialNotes
        ? 'Mark Chiarello, whose full credited name is long enough to wrap across several lines even on a narrow phone'
        : 'Mark Chiarello',
      normalized_roles: ['artist', 'editor', 'penciler'],
      average_rating: 4.8,
      ratings_count: 1,
      read_unrated_count: 1,
      upcoming_count: 1,
    },
    coverage,
    role_stats: [
      { role: 'artist', issue_count: 4, rated_issue_count: 1, average_rating: 4.8 },
      { role: 'penciler', issue_count: 2, rated_issue_count: 0, average_rating: null },
    ],
    rated_issues: [
      {
        issue_id: 11,
        issue_number: '1',
        thread_id: 1,
        thread_title: partialNotes
          ? 'Wolverine, a series whose full title is long enough to wrap onto a second line'
          : 'Wolverine',
        status: 'read',
        roles: ['penciler'],
        effective_rating: 5,
        rating_timestamp: '2026-01-02T00:00:00Z',
        sort_key: '11',
      },
    ],
    read_unrated_issues: [
      {
        issue_id: 13,
        issue_number: '3',
        thread_id: 2,
        thread_title: 'Hellboy',
        status: 'read',
        roles: ['artist'],
        effective_rating: null,
        rating_timestamp: null,
        sort_key: '13',
      },
    ],
    upcoming_issues: [
      {
        issue_id: 14,
        issue_number: '4',
        thread_id: 3,
        thread_title: 'B.P.R.D.',
        status: 'unread',
        roles: ['artist'],
        effective_rating: null,
        rating_timestamp: null,
        sort_key: '0000001:0000004:14',
      },
    ],
    // Highlighted issue thumbnails also render the shared cover.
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
      highest_rated_issues: [
        {
          issue_id: 11,
          issue_number: '1',
          thread_id: 1,
          thread_title: 'Wolverine',
          status: 'read',
          roles: ['penciler'],
          effective_rating: 5,
          rating_timestamp: '2026-01-02T00:00:00Z',
          sort_key: '11',
        },
      ],
      lowest_rated_issues: [],
    },
    series_groups: [],
    series_groups_total: 0,
    series_groups_complete: true,
    headline_roles: ['artist', 'penciler'],
    rating_distribution: null,
    next_cursor: null,
  }
}

export function issueCard(
  issue: (typeof STRIP_ISSUES)[number],
  coverUrl: string = coverDataUrl(issue.ratio),
) {
  return {
    issue_id: issue.issueId,
    thread_id: issue.issueId,
    thread_title: issue.title,
    issue_number: issue.number,
    status: issue.issueId === 14 ? 'unread' : 'read',
    rating: issue.issueId === 11 ? 5 : null,
    mapping_state: 'confirmed',
    has_confirmed_identity: true,
    comicvine_issue_id: '4000-1',
    cover_image_url: coverUrl,
  }
}