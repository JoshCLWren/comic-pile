import { describe, expect, it } from 'vitest'
import {
  computeThrowSpatialBounds,
  getThrowTumbleSpatialPosition,
} from '../../components/diceThrowSpatial'
import { createDiceLaunchContext, resolveThrowSeed } from '../../components/diceThrowMotion'

describe('depth debug', () => {
  it('prints the tumble depth trace for failing seeds', () => {
    const bounds = computeThrowSpatialBounds(1.56, 4, 1)
    for (const entropy of [0.004, 0.37, 0.5]) {
      const launch = createDiceLaunchContext(0, 0, entropy)
      const seed = resolveThrowSeed(launch)
      const rows: string[] = []
      for (let t = 0; t <= 144; t += 16) {
        rows.push(getThrowTumbleSpatialPosition(t, 6, launch, bounds).z.toFixed(4))
      }
      console.log(`entropy=${entropy} seed=${seed} depth trace: ${rows.join(' ')}`)
    }
    // Replicate depthPhaseFor locally for verification.
    const seedUnit = (seed: number, salt: number): number => {
      const x = Math.sin(seed * 127.1 + salt * 311.7) * 43758.5453123
      return x - Math.floor(x)
    }
    for (const entropy of [0.004, 0.37, 0.5]) {
      const launch = createDiceLaunchContext(0, 0, entropy)
      const seed = resolveThrowSeed(launch)
      const position = seedUnit(seed, 117) * ((2 * Math.PI) / 3)
      const sixth = Math.PI / 6
      const third = Math.PI / 3
      const phase = position < sixth
        ? position
        : position < sixth + third
          ? (5 * Math.PI) / 6 + (position - sixth)
          : (11 * Math.PI) / 6 + (position - sixth - third)
      console.log(`entropy=${entropy} phase=${phase.toFixed(3)} sinPhase=${Math.sin(phase).toFixed(3)} cosPhase=${Math.cos(phase).toFixed(3)}`)
    }
    expect(true).toBe(true)
  })
})
