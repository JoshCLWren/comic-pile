import { describe, expect, it } from 'vitest'
import { chooseSelectionAnimation } from '../pages/RollPage/selectionAnimations'

describe('chooseSelectionAnimation', () => {
  it('uses the die for supported die-matching pool sizes', () => {
    for (const poolSize of [2, 4, 6, 8, 10, 12, 20]) {
      expect(chooseSelectionAnimation({ poolSize })).toEqual({
        id: 'die',
        reason: 'die-matching-pool',
      })
    }
  })

  it('does not select a roll animation for an empty pool', () => {
    expect(chooseSelectionAnimation({ poolSize: 0 })).toEqual({
      id: 'die',
      reason: 'empty-pool',
    })
  })

  it('uses a non-die alternative for non-die pool sizes', () => {
    for (const poolSize of [1, 3, 5, 7, 9, 11, 13, 21, 100]) {
      const choice = chooseSelectionAnimation({ poolSize })
      expect(choice.id).not.toBe('die')
      expect(['wheel', 'longbox', 'deck', 'grid']).toContain(choice.id)
    }
  })

  it('falls back to the always-unlocked wheel when history is unavailable', () => {
    expect(chooseSelectionAnimation({ poolSize: 7, preference: 'auto', unlock: null })).toEqual({
      id: 'wheel',
      reason: 'rotation',
    })
  })

  it('honors an unlocked preferred non-die animation', () => {
    expect(
      chooseSelectionAnimation({
        poolSize: 7,
        preference: 'longbox',
        unlock: { completedReads: 10, distinctSeriesRead: 0, completedRollCount: 3 },
      }),
    ).toEqual({ id: 'longbox', reason: 'preferred' })
  })

  it('falls back to rotation when the preferred animation is locked', () => {
    expect(
      chooseSelectionAnimation({
        poolSize: 7,
        preference: 'grid',
        unlock: { completedReads: 10, distinctSeriesRead: 0, completedRollCount: 0 },
      }),
    ).toEqual({ id: 'wheel', reason: 'rotation' })
  })

  it('treats die preference as auto for non-die pools', () => {
    expect(
      chooseSelectionAnimation({
        poolSize: 7,
        preference: 'die',
        unlock: { completedReads: 10, distinctSeriesRead: 0, completedRollCount: 1 },
      }),
    ).toEqual({ id: 'longbox', reason: 'rotation' })
  })

  it('rotates deterministically by completedRollCount across the unlocked non-die set', () => {
    const unlock = { completedReads: 50, distinctSeriesRead: 7, completedRollCount: 0 }
    // eligible order: wheel, longbox, deck, grid
    expect(chooseSelectionAnimation({ poolSize: 7, unlock: { ...unlock, completedRollCount: 0 } }).id).toBe('wheel')
    expect(chooseSelectionAnimation({ poolSize: 7, unlock: { ...unlock, completedRollCount: 1 } }).id).toBe('longbox')
    expect(chooseSelectionAnimation({ poolSize: 7, unlock: { ...unlock, completedRollCount: 2 } }).id).toBe('deck')
    expect(chooseSelectionAnimation({ poolSize: 7, unlock: { ...unlock, completedRollCount: 3 } }).id).toBe('grid')
    expect(chooseSelectionAnimation({ poolSize: 7, unlock: { ...unlock, completedRollCount: 4 } }).id).toBe('wheel')
  })

  it('applies unlock thresholds from history counts', () => {
    expect(chooseSelectionAnimation({ poolSize: 7, unlock: { completedReads: 9, distinctSeriesRead: 99, completedRollCount: 1 } }).id).toBe('wheel')
    expect(chooseSelectionAnimation({ poolSize: 7, unlock: { completedReads: 10, distinctSeriesRead: 0, completedRollCount: 1 } }).id).toBe('longbox')
    expect(chooseSelectionAnimation({ poolSize: 7, unlock: { completedReads: 25, distinctSeriesRead: 2, completedRollCount: 2 } }).id).toBe('wheel')
    expect(chooseSelectionAnimation({ poolSize: 7, unlock: { completedReads: 25, distinctSeriesRead: 3, completedRollCount: 2 } }).id).toBe('deck')
    expect(chooseSelectionAnimation({ poolSize: 7, unlock: { completedReads: 50, distinctSeriesRead: 6, completedRollCount: 3 } }).id).toBe('wheel')
    expect(chooseSelectionAnimation({ poolSize: 7, unlock: { completedReads: 50, distinctSeriesRead: 7, completedRollCount: 3 } }).id).toBe('grid')
  })
})
