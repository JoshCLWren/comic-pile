import { describe, expect, it } from 'vitest'
import {
  computeThrowSpatialBounds,
  createThrowSpatialLanding,
  getThrowTumbleSpatialPosition,
  getThrowTumbleSpatialVelocity,
  sampleThrowSpatialLanding,
} from '../../components/diceThrowSpatial'
import {
  createDiceLaunchContext,
  getThrowInitialVelocity,
  quaternionFromEuler,
  resolveThrowLandingDuration,
} from '../../components/diceThrowMotion'
import { getSettledFaceRotation } from '../../components/diceMotion'

describe('spatial depth degeneracy diagnostic', () => {
  it('counts seeds with no toward-camera or no away-camera phase', () => {
    const bounds = computeThrowSpatialBounds(1.56, 4, 1)
    let noToward = 0
    let noAway = 0
    let total = 0
    let minMaxZ = Infinity
    let absMinZ = Infinity
    const examples: number[] = []
    for (let i = 0; i < 400; i += 1) {
      const entropy = (i + 0.5) / 400
      const launch = createDiceLaunchContext(0, 0, entropy)
      const sides = 6
      const responseAt = 144
      const start = getThrowTumbleSpatialPosition(responseAt, sides, launch, bounds)
      const velocity = getThrowTumbleSpatialVelocity(responseAt, sides, launch, bounds)
      const target = getSettledFaceRotation(5, sides, null)
      const duration = resolveThrowLandingDuration(
        500 - responseAt,
        quaternionFromEuler({ x: 0, y: 0, z: 0 }),
        target,
        getThrowInitialVelocity(sides, launch),
        sides,
        launch,
      )
      const plan = createThrowSpatialLanding(start, velocity, duration, sides, launch, bounds)
      let maxZ = -Infinity
      let minZ = Infinity
      for (let t = 0; t <= responseAt; t += 8) {
        const z = getThrowTumbleSpatialPosition(t, sides, launch, bounds).z
        maxZ = Math.max(maxZ, z)
        minZ = Math.min(minZ, z)
      }
      for (let t = 0; t <= duration; t += 8) {
        const z = sampleThrowSpatialLanding(plan, t).z
        maxZ = Math.max(maxZ, z)
        minZ = Math.min(minZ, z)
      }
      total += 1
      minMaxZ = Math.min(minMaxZ, maxZ)
      absMinZ = Math.min(absMinZ, Math.abs(minZ))
      if (maxZ < 0.01) {
        noToward += 1
        if (examples.length < 8) examples.push(Number(entropy.toFixed(3)))
      }
      if (minZ > -0.01) noAway += 1
    }
    console.log(`total=${total} noTowardCamera=${noToward} (${((noToward / total) * 100).toFixed(1)}%) noAwayCamera=${noAway} (${((noAway / total) * 100).toFixed(1)}%) weakestToward=${minMaxZ.toFixed(4)} weakestAway=${absMinZ.toFixed(4)} examples=${examples.join(',')}`)
    expect(true).toBe(true)
  })
})
