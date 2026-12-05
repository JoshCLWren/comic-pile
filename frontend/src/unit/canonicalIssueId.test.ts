import { describe, expect, it } from 'vitest'
import { canonicalIssueId, canonicalIssueIds } from '../utils/canonicalIssueId'

describe('canonicalIssueId', () => {
  it('accepts only positive integer owned issue ids', () => {
    expect(canonicalIssueId(7)).toBe(7)
    expect(canonicalIssueId(1)).toBe(1)
    for (const value of [0, -1, 1.5, Number.NaN, Number.POSITIVE_INFINITY, null, undefined]) {
      expect(canonicalIssueId(value)).toBeNull()
    }
  })

  it('rejects non-numeric provider ids instead of coercing them', () => {
    expect(canonicalIssueId('7')).toBeNull()
    expect(canonicalIssueId({ issue_id: 7 })).toBeNull()
  })
})

describe('canonicalIssueIds', () => {
  it('drops non-canonical values, preserves order and removes duplicates', () => {
    expect(canonicalIssueIds([5, null, 5, 0, 3, undefined, -2, 3, 1.5, 8])).toEqual([
      5, 3, 8,
    ])
  })

  it('returns an empty list when nothing is owned', () => {
    expect(canonicalIssueIds([])).toEqual([])
    expect(canonicalIssueIds([null, undefined, 0])).toEqual([])
  })
})
