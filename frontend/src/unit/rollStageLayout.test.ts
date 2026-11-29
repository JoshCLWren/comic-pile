import { describe, expect, it } from 'vitest'
import {
  HERO_DIE_MAX_SIZE,
  HERO_DIE_MIN_SIZE,
  PRODUCTION_DICE_SIDES,
  computeHeroDieSize,
  resolveHeroCameraDistance,
  resolveProductionDie,
} from '../pages/RollPage/rollStageLayout'

describe('Roll hero stage geometry (#6045)', () => {
  it('uses exactly the production dice and falls back to d6', () => {
    expect([...PRODUCTION_DICE_SIDES]).toEqual([2, 4, 6, 8, 10, 12, 20])
    expect(resolveProductionDie(3)).toBe(6)
    expect(resolveProductionDie(0)).toBe(6)
    expect(resolveProductionDie(Number.NaN)).toBe(6)
  })

  it('frames every production solid closer than the shared renderer default', () => {
    for (const die of PRODUCTION_DICE_SIDES) {
      const distance = resolveHeroCameraDistance(die)
      expect(distance, `d${die} camera distance`).toBeGreaterThan(1.5)
      expect(distance, `d${die} camera distance`).toBeLessThan(4)
    }
  })

  it('sizes from the limiting measured dimension, not from a breakpoint', () => {
    expect(computeHeroDieSize(1400, 700)).toBe(628)
    expect(computeHeroDieSize(390, 844)).toBe(366)
    expect(computeHeroDieSize(844, 390)).toBe(318)
    expect(computeHeroDieSize(320, 568)).toBe(296)
  })

  it('keeps geometry finite, bounded and positive during layout transitions', () => {
    expect(computeHeroDieSize(0, 0)).toBe(HERO_DIE_MIN_SIZE)
    expect(computeHeroDieSize(Number.NaN, 900)).toBe(HERO_DIE_MIN_SIZE)
    expect(computeHeroDieSize(900, Number.NaN)).toBe(HERO_DIE_MIN_SIZE)
    expect(computeHeroDieSize(900, Number.POSITIVE_INFINITY)).toBe(HERO_DIE_MIN_SIZE)
    expect(computeHeroDieSize(4000, 4000)).toBe(HERO_DIE_MAX_SIZE)
    for (const die of PRODUCTION_DICE_SIDES) {
      expect(Number.isFinite(resolveHeroCameraDistance(die))).toBe(true)
    }
  })
})
