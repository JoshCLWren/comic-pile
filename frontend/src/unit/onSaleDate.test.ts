import { describe, expect, it } from 'vitest'
import { formatOnSaleDate, onSaleDateInputError } from '../utils/onSaleDate'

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

describe('formatOnSaleDate', () => {
  it('renders an exact day without a timezone shift', () => {
    expect(formatOnSaleDate('2026-12-16')).toBe('Dec 16')
    expect(formatOnSaleDate('2026-01-01')).toBe('Jan 1')
    expect(formatOnSaleDate('2024-02-29')).toBe('Feb 29')
  })

  it('leaves unknown or malformed values alone instead of inventing a day', () => {
    expect(formatOnSaleDate(null)).toBe('')
    expect(formatOnSaleDate(undefined)).toBe('')
    expect(formatOnSaleDate('')).toBe('')
    expect(formatOnSaleDate('2026-12')).toBe('2026-12')
    expect(formatOnSaleDate('2026-13-40')).toBe('2026-13-40')
  })
})
