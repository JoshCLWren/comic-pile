import { describe, expect, it } from 'vitest'
import { advanceIdleHover } from '../components/diceIdleHover'

describe('idle mouse hover', () => {
  it('slows monotonically over 300 ms, never stops, then eases back out', () => {
    const state = { progress: 0, x: 0, y: 0 }
    const pointer = { x: 1, y: -1 }
    let previous = 1
    for (let frame = 1; frame <= 6; frame++) {
      const pose = advanceIdleHover(state, pointer, 50)
      expect(pose.speed).toBeLessThan(previous)
      expect(pose.speed).toBeGreaterThan(0)
      previous = pose.speed
    }
    expect(previous).toBeCloseTo(0.4)
    expect(advanceIdleHover(state, pointer, 1000).speed).toBeCloseTo(0.4)
    for (let frame = 1; frame <= 6; frame++) {
      const pose = advanceIdleHover(state, null, 50)
      expect(pose.speed).toBeGreaterThan(previous)
      previous = pose.speed
    }
    expect(previous).toBeCloseTo(1)
  })

  it('keeps a neutral touch pose and tilts only toward a supplied point', () => {
    const state = { progress: 0, x: 0, y: 0 }
    expect(advanceIdleHover(state, null, 500)).toMatchObject({ speed: 1, tiltX: 0, tiltY: 0 })
    const tilted = advanceIdleHover(state, { x: -1, y: 1 }, 300)
    expect(tilted.tiltX).toBeGreaterThan(0)
    expect(tilted.tiltY).toBeLessThan(0)
    const restored = advanceIdleHover(state, null, 300)
    expect(Math.abs(restored.tiltX) + Math.abs(restored.tiltY)).toBe(0)
  })
})
