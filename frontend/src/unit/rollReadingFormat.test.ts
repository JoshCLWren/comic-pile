import { describe, expect, it } from 'vitest'
import { formatOf, isPhysicalTag, withFormat } from '../pages/RollPage/rollReadingFormat'
import type { RollTagFilterDraft } from '../hooks/useRollTagFilters'

const PHYSICAL = 900
const draft = (include: number[], exclude: number[], mode: 'any' | 'all' = 'any'): RollTagFilterDraft => ({
  includeTagIds: include,
  excludeTagIds: exclude,
  includeMode: mode,
})

describe('Roll reading format (#6776)', () => {
  it('matches only the private tag named physical', () => {
    expect(isPhysicalTag({ id: 1, name: 'Physical', normalized_name: 'physical', scope: 'private' })).toBe(true)
    expect(isPhysicalTag({ id: 2, name: 'physical', normalized_name: 'physical', scope: 'global' })).toBe(false)
    expect(isPhysicalTag({ id: 3, name: 'physical-variant', normalized_name: 'physical-variant', scope: 'private' })).toBe(false)
  })

  it('reports the format the filters enforce', () => {
    expect(formatOf(draft([], []), PHYSICAL)).toBe('all')
    expect(formatOf(draft([PHYSICAL], []), PHYSICAL)).toBe('physical')
    expect(formatOf(draft([7, PHYSICAL], [], 'all'), PHYSICAL)).toBe('physical')
    expect(formatOf(draft([7, PHYSICAL], []), PHYSICAL)).toBe('mixed')
    expect(formatOf(draft([7], [PHYSICAL]), PHYSICAL)).toBe('digital')
  })

  it('keeps unrelated include and exclude tags for every choice', () => {
    const start = draft([7], [8], 'all')
    expect(withFormat(start, PHYSICAL, 'physical')).toEqual({ kind: 'apply', draft: draft([7, PHYSICAL], [8], 'all') })
    expect(withFormat(start, PHYSICAL, 'digital')).toEqual({ kind: 'apply', draft: draft([7], [8, PHYSICAL], 'all') })
    expect(withFormat(draft([7, PHYSICAL], [8], 'all'), PHYSICAL, 'all')).toEqual({ kind: 'apply', draft: draft([7], [8], 'all') })
    expect(withFormat(draft([7], [8, PHYSICAL]), PHYSICAL, 'physical')).toEqual({
      kind: 'needs-match-all',
      draft: draft([7, PHYSICAL], [8], 'all'),
      otherIncludeCount: 1,
    })
  })

  it('never widens the pool: Physical with other Match any includes asks to switch to Match all', () => {
    const change = withFormat(draft([7, 8], []), PHYSICAL, 'physical')
    expect(change).toEqual({ kind: 'needs-match-all', draft: draft([7, 8, PHYSICAL], [], 'all'), otherIncludeCount: 2 })
    expect(withFormat(draft([], []), PHYSICAL, 'physical')).toEqual({ kind: 'apply', draft: draft([PHYSICAL], []) })
  })
})
