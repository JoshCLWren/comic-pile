import { describe, expect, it } from 'vitest'
import {
  buildCreatorExhibits,
  exhibitCovers,
  filterExhibitIssues,
  formatCreatorRoles,
  isExhibitEligible,
} from '../components/creatorShowcase'
import type { CreatorShowcaseIssue, CreatorShowcaseResponse, CreatorShowcaseScene } from '../services/api-creators'

const COVERAGE = {
  rated_issues_total: 12,
  rated_issues_with_creator_metadata: 12,
  ratings_complete: true,
  read_unrated_issues_total: 0,
  read_unrated_issues_with_creator_metadata: 0,
  read_unrated_complete: true,
  unread_issues_total: 0,
  unread_issues_with_creator_metadata: 0,
  upcoming_complete: true,
}

function issue(id: number, rating: number | null = 4, cover = `https://comicvine.gamespot.com/a/uploads/original/1/${id}.jpg`) {
  return {
    issue_id: id,
    issue_number: String(id),
    thread_id: id,
    thread_title: `Series ${id}`,
    effective_rating: rating,
    cover_url: cover,
  }
}

function scene(overrides: Partial<CreatorShowcaseScene> = {}): CreatorShowcaseScene {
  return {
    canonical_creator_key: 'creator:1',
    display_name: 'Alan Moore',
    average_rating: 4.79,
    ratings_count: 56,
    credited_roles: ['writer', 'artist'],
    coverage: COVERAGE,
    issues: Array.from({ length: 6 }, (_, index) => issue(index + 1)),
    ...overrides,
  }
}

function response(
  scenes: CreatorShowcaseScene[],
  fallbackIssues: CreatorShowcaseIssue[] = [],
): CreatorShowcaseResponse {
  return { scenes, fallback: { issues: fallbackIssues } }
}

describe('creator showcase helpers (#7225)', () => {
  it('formats normalized roles in canonical order with human-readable labels', () => {
    expect(formatCreatorRoles(['artist', 'writer'])).toBe('Writer / Artist')
    expect(
      formatCreatorRoles(['cover', 'letterer', 'colorist', 'inker', 'penciler', 'artist', 'writer']),
    ).toBe('Writer / Artist / Penciler / Inker / Colorist / Letterer / Cover artist')
    expect(formatCreatorRoles(['writer', 'writer', 'editor'])).toBe('Writer / Editor')
    expect(formatCreatorRoles([])).toBe('')
  })

  it('rejects the Scot Eaton case: one rated cover and one unrated credited comic', () => {
    const scot = scene({
      canonical_creator_key: 'creator:scot',
      display_name: 'Scot Eaton',
      ratings_count: 1,
      average_rating: 4,
      credited_roles: ['penciler', 'artist'],
      issues: [
        issue(1, 4, 'https://comicvine.gamespot.com/a/uploads/original/1/showcase96-4.jpg'),
        issue(2, null, 'https://comicvine.gamespot.com/a/uploads/original/1/doompatrol-70.jpg'),
      ],
    })
    const fallback = [
      issue(301, 5, 'https://comicvine.gamespot.com/a/uploads/original/1/xmen.jpg'),
      issue(302, 5, 'https://comicvine.gamespot.com/a/uploads/original/1/bprd.jpg'),
      issue(303, 5, 'https://comicvine.gamespot.com/a/uploads/original/1/thanos.jpg'),
    ]
    expect(buildCreatorExhibits(response([scot], fallback))).toEqual([])
  })

  it('requires six distinct rated comics and six distinct usable covers', () => {
    const five = scene({ issues: Array.from({ length: 5 }, (_, index) => issue(index + 1)) })
    expect(buildCreatorExhibits(response([five]))).toEqual([])

    const alias = scene({
      issues: [
        ...Array.from({ length: 5 }, (_, index) => issue(index + 1)),
        issue(6, 4, 'https://comicvine.gamespot.com/a/uploads/scale_small/1/1.jpg'),
      ],
    })
    expect(buildCreatorExhibits(response([alias]))).toEqual([])

    const unrated = scene({
      issues: [
        ...Array.from({ length: 5 }, (_, index) => issue(index + 1)),
        issue(6, null),
      ],
    })
    expect(buildCreatorExhibits(response([unrated]))).toEqual([])

    const eligible = scene()
    const exhibits = buildCreatorExhibits(response([eligible]))
    expect(exhibits).toHaveLength(1)
    expect(exhibits[0].issues).toHaveLength(6)
    expect(exhibits[0].ratingsCount).toBe(56)
    expect(exhibits[0].averageRating).toBe(4.79)
  })

  it('caps one exhibit at 64 distinct covers and keeps full-population stats', () => {
    const many = scene({
      issues: Array.from({ length: 80 }, (_, index) => issue(index + 1)),
    })
    const [exhibit] = buildCreatorExhibits(response([many]))
    expect(exhibit.issues).toHaveLength(64)
    expect(exhibit.ratingsCount).toBe(56)
    expect(exhibit.averageRating).toBe(4.79)
  })

  it('filters failed covers and reports eligibility below the six-cover floor', () => {
    const [exhibit] = buildCreatorExhibits(response([scene()]))
    const broken = new Set([
      'https://comicvine.gamespot.com/a/uploads/scale_small/1/1.jpg',
    ])
    const remaining = filterExhibitIssues(exhibit, broken)
    expect(remaining).toHaveLength(5)
    expect(isExhibitEligible(remaining)).toBe(false)
    expect(exhibitCovers(remaining).map((cover) => cover.coverUrl)).not.toContain(
      'https://comicvine.gamespot.com/a/uploads/original/1/1.jpg',
    )
  })
})
