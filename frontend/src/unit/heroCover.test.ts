import { describe, expect, it } from 'vitest'
import {
  getHeroCoverImageUrl,
  getHeroFallbackIssueIds,
  getHeroIssueCardIds,
} from '../pages/thread-detail/heroCover'

const issues = [{ id: 1 }, { id: 2 }, { id: 3 }]

describe('getHeroFallbackIssueIds', () => {
  it('loads every issue for a collapsed series with no next issue', () => {
    expect(
      getHeroFallbackIssueIds({ issuesExpanded: false, noNextIssue: true, issuesError: false, issues }),
    ).toEqual([1, 2, 3])
  })

  it('does not duplicate the expanded issue list', () => {
    expect(
      getHeroFallbackIssueIds({ issuesExpanded: true, noNextIssue: true, issuesError: false, issues }),
    ).toEqual([])
  })

  it('leaves the fallback empty while a next issue exists', () => {
    expect(
      getHeroFallbackIssueIds({ issuesExpanded: false, noNextIssue: false, issuesError: false, issues }),
    ).toEqual([])
  })

  it('leaves the fallback empty when the issue read failed', () => {
    expect(
      getHeroFallbackIssueIds({ issuesExpanded: false, noNextIssue: true, issuesError: true, issues }),
    ).toEqual([])
  })
})

describe('getHeroIssueCardIds', () => {
  it('prioritizes the next boundary card and keeps visible rows', () => {
    expect(
      getHeroIssueCardIds({ nextBoundaryIssueId: 9, visibleCardIds: [1, 2], heroFallbackIssueIds: [3] }),
    ).toEqual([9, 1, 2])
  })

  it('uses the fallback ids when there is no next boundary issue', () => {
    expect(
      getHeroIssueCardIds({ nextBoundaryIssueId: null, visibleCardIds: [1, 2], heroFallbackIssueIds: [3] }),
    ).toEqual([1, 2, 3])
  })
})

describe('getHeroCoverImageUrl', () => {
  it('uses the next boundary issue cover when one exists', () => {
    expect(
      getHeroCoverImageUrl({
        nextBoundaryIssueId: 9,
        noNextIssue: false,
        issues,
        cardsByIssue: new Map([[9, { cover_image_url: 'https://cdn.example/9.jpg' }]]),
      }),
    ).toBe('https://cdn.example/9.jpg')
  })

  it('shows no cover when the next boundary card has no art', () => {
    expect(
      getHeroCoverImageUrl({
        nextBoundaryIssueId: 9,
        noNextIssue: false,
        issues,
        cardsByIssue: new Map([[9, { cover_image_url: null }]]),
      }),
    ).toBeNull()
    expect(
      getHeroCoverImageUrl({ nextBoundaryIssueId: 9, noNextIssue: false, issues, cardsByIssue: new Map() }),
    ).toBeNull()
  })

  it('shows no cover while a next issue exists but its id is not known yet', () => {
    expect(
      getHeroCoverImageUrl({
        nextBoundaryIssueId: null,
        noNextIssue: false,
        issues,
        cardsByIssue: new Map([[1, { cover_image_url: 'https://cdn.example/1.jpg' }]]),
      }),
    ).toBeNull()
  })

  it('falls back to the first issue cover when there is no next issue', () => {
    expect(
      getHeroCoverImageUrl({
        nextBoundaryIssueId: null,
        noNextIssue: true,
        issues,
        cardsByIssue: new Map([
          [1, { cover_image_url: null }],
          [2, { cover_image_url: 'https://cdn.example/2.jpg' }],
          [3, { cover_image_url: 'https://cdn.example/3.jpg' }],
        ]),
      }),
    ).toBe('https://cdn.example/2.jpg')
  })

  it('shows no cover only when no issue has resolvable art', () => {
    expect(
      getHeroCoverImageUrl({
        nextBoundaryIssueId: null,
        noNextIssue: true,
        issues,
        cardsByIssue: new Map([
          [1, { cover_image_url: null }],
          [2, {}],
        ]),
      }),
    ).toBeNull()
    expect(
      getHeroCoverImageUrl({ nextBoundaryIssueId: null, noNextIssue: true, issues: [], cardsByIssue: new Map() }),
    ).toBeNull()
  })
})
