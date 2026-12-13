import { describe, expect, it } from 'vitest'
import { onSaleDateInputError } from '../utils/onSaleDate'

describe('onSaleDateInputError', () => {
  it('accepts an empty value as unknown and exact calendar days', () => {
    expect(onSaleDateInputError('')).toBeNull()
    expect(onSaleDateInputError('  ')).toBeNull()
    expect(onSaleDateInputError('2026-12-16')).toBeNull()
    expect(onSaleDateInputError('2024-02-29')).toBeNull()
  })

  it('rejects partial, timestamped and impossible days with actionable text', () => {
    for (const raw of ['2026-12', '2026-1-05', '2026-12-16T00:00:00Z', '16/12/2026']) {
      expect(onSaleDateInputError(raw)).toMatch(/YYYY-MM-DD/)
    }
    for (const raw of ['2026-02-30', '2026-13-01', '2025-02-29']) {
      expect(onSaleDateInputError(raw)).toMatch(/does not exist/)
    }
  })
})
