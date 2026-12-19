import { describe, expect, it, vi } from 'vitest'
import {
  computeThrowSpatialBounds,
  createThrowSpatialLanding,
  getThrowTumbleSpatialPosition,
  getThrowTumbleSpatialVelocity,
  sampleThrowSpatialLanding,
} from '../../components/diceThrowSpatial'
import { createDiceLaunchContext, resolveThrowLandingDuration, getThrowInitialVelocity } from '../../components/diceThrowMotion'
import { quaternionFromEuler } from '../../components/diceThrowMotion'
import { getSettledFaceRotation } from '../../components/diceMotion'

describe('spatial profile diagnostic', () => {
  it('prints the production-geometry flight for the stubbed spec seed', () => {
    vi.spyOn(Math, 'random').mockReturnValue(0.37)
    const launch = createDiceLaunchContext(0, 0)
    const seed = resolveThrowSeedSafe(launch)
    console.log('launch', JSON.stringify(launch), 'resolvedSeed', seed)
    const bounds = computeThrowSpatialBounds(1.56, 4, 1)
    console.log('bounds', JSON.stringify(bounds))
    const sides = 6
    const responseAt = 144
    const start = getThrowTumbleSpatialPosition(responseAt, sides, launch, bounds)
    const velocity = getThrowTumbleSpatialVelocity(responseAt, sides, launch, bounds)
    const remaining = 500 - responseAt
    const target = getSettledFaceRotation(5, sides, null)
    const duration = resolveThrowLandingDuration(
      remaining,
      quaternionFromEuler({ x: 0, y: 0, z: 0 }),
      target,
      getThrowInitialVelocity(sides, launch),
      sides,
      launch,
    )
    console.log('start', JSON.stringify(start), 'velocity', JSON.stringify(velocity), 'duration', duration)
    const plan = createThrowSpatialLanding(start, velocity, duration, sides, launch, bounds)
    console.log('waves', JSON.stringify(plan.waves), 'bounce', plan.bounce)
    const rows: string[] = []
    for (let t = 0; t <= 144; t += 16) {
      const p = getThrowTumbleSpatialPosition(t, sides, launch, bounds)
      rows.push(`tumble t=${t} x=${p.x.toFixed(4)} y=${p.y.toFixed(4)} z=${p.z.toFixed(4)}`)
    }
    for (let t = 0; t <= duration; t += 16) {
      const p = sampleThrowSpatialLanding(plan, t)
      rows.push(`landing t=${t} x=${p.x.toFixed(4)} y=${p.y.toFixed(4)} z=${p.z.toFixed(4)}`)
    }
    console.log(rows.join('\n'))
    expect(true).toBe(true)
  })
})

function resolveThrowSeedSafe(launch: ReturnType<typeof createDiceLaunchContext>): number {
  // Local re-export to avoid an extra import cycle in the diagnostic only.
  return resolveThrowSeedImpl(launch)
}

import { resolveThrowSeed as resolveThrowSeedImpl } from '../../components/diceThrowMotion'
