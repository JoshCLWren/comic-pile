import { describe, expect, it } from 'vitest'
import { resolveDisplayedPool } from '../pages/RollPage/displayPool'
import type { RollBootstrapThread } from '../types/rollBootstrap'

const pool: RollBootstrapThread[] = [
  { id: 1, title: 'Alpha', format: 'Comic' },
  { id: 2, title: 'Beta', format: 'Comic' },
  { id: 3, title: 'Gamma', format: 'Comic' },
]

describe('resolveDisplayedPool (#6027)', () => {
  it('keeps the whole pool when the scoped query has not settled', () => {
    expect(resolveDisplayedPool(pool, null)).toEqual(pool)
    expect(resolveDisplayedPool(pool)).toEqual(pool)
  })

  it('treats an explicitly empty scoped result as zero eligible faces', () => {
    expect(resolveDisplayedPool(pool, [])).toEqual([])
  })

  it('projects ids in scoped rank order and skips ids missing from the pool', () => {
    expect(resolveDisplayedPool(pool, [3, 99, 1])).toEqual([pool[2], pool[0]])
  })

  it('emits one face per id even when the scoped ids repeat', () => {
    expect(resolveDisplayedPool(pool, [2, 2, 3, 2])).toEqual([pool[1], pool[2]])
  })

  it('returns an empty pool for an empty bootstrap', () => {
    expect(resolveDisplayedPool([], [1, 2])).toEqual([])
  })
})
