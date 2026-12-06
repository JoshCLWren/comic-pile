import { describe, expect, it } from 'vitest'

import {
  getHeroCoverImageUrl,
  getHeroFallbackIssueIds,
  getHeroIssueCardIds,
} from '../pages/thread-detail/heroCover'

const issues = [{ id: 43 }, { id: 48 }]
const partialCards = new Map([
  [43, { cover_image_url: null }],
  [48, { cover_image_url: 'https://cdn.example/48.jpg' }],
])

describe('series hero cover resolution (#6209)', () => {
  it('requests fallback cards only for a collapsed series with no next issue', () => {
    expect(
      getHeroFallbackIssueIds({ issuesExpanded: false, noNextIssue: true, issuesError: false, issues }),
    ).toEqual([43, 48])
    expect(
      getHeroFallbackIssueIds({ issuesExpanded: true, noNextIssue: true, issuesError: false, issues }),
    ).toEqual([])
    expect(
      getHeroFallbackIssueIds({ issuesExpanded: false, noNextIssue: false, issuesError: false, issues }),
    ).toEqual([])
    expect(
      getHeroFallbackIssueIds({ issuesExpanded: false, noNextIssue: true, issuesError: true, issues }),
    ).toEqual([])
  })

  it('keeps the next boundary issue ahead of the visible and fallback cards', () => {
    expect(
      getHeroIssueCardIds({ nextBoundaryIssueId: 7, visibleCardIds: [1], heroFallbackIssueIds: [2] }),
    ).toEqual([7, 1])
    expect(
      getHeroIssueCardIds({ nextBoundaryIssueId: null, visibleCardIds: [1], heroFallbackIssueIds: [2] }),
    ).toEqual([1, 2])
  })

  it('prefers the next issue cover, then the first resolvable issue cover', () => {
    expect(
      getHeroCoverImageUrl({
        nextBoundaryIssueId: 7,
        noNextIssue: false,
        issues,
        cardsByIssue: new Map([[7, { cover_image_url: 'https://cdn.example/7.jpg' }]]),
      }),
    ).toBe('https://cdn.example/7.jpg')
    expect(
      getHeroCoverImageUrl({ nextBoundaryIssueId: 7, noNextIssue: false, issues, cardsByIssue: new Map() }),
    ).toBeNull()
    expect(
      getHeroCoverImageUrl({ nextBoundaryIssueId: null, noNextIssue: false, issues, cardsByIssue: partialCards }),
    ).toBeNull()
    expect(
      getHeroCoverImageUrl({ nextBoundaryIssueId: null, noNextIssue: true, issues, cardsByIssue: partialCards }),
    ).toBe('https://cdn.example/48.jpg')
    expect(
      getHeroCoverImageUrl({ nextBoundaryIssueId: null, noNextIssue: true, issues, cardsByIssue: new Map() }),
    ).toBeNull()
  })
})
