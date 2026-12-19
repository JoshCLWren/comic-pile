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
    const thresholds = [0.01, 0.02]
    const counts = thresholds.map(() => ({ noToward: 0, noAway: 0 }))
    const weakest = thresholds.map(() => ({ toward: Infinity, away: Infinity }))
    let total = 0
    const responses = [60, 120, 200, 300, 400]
    for (let i = 0; i < 200; i += 1) {
      const entropy = (i + 0.5) / 200
      const launch = createDiceLaunchContext(0, 0, entropy)
      const sides = 6
      for (const responseAt of responses) {
        const start = getThrowTumbleSpatialPosition(responseAt, sides, launch, bounds)
        const velocity = getThrowTumbleSpatialVelocity(responseAt, sides, launch, bounds)
        const target = getSettledFaceRotation(5, sides, null)
        const remaining = 500 - responseAt
        const duration = remaining >= 120
          ? remaining
          : resolveThrowLandingDuration(
            remaining,
            quaternionFromEuler({ x: 0, y: 0, z: 0 }),
            target,
            getThrowInitialVelocity(sides, launch),
            sides,
            launch,
          )
        const plan = createThrowSpatialLanding(start, velocity, duration, sides, launch, bounds)
        let maxZ = -Infinity
        let minZ = Infinity
        for (let t = 0; t <= responseAt; t += 6) {
          const z = getThrowTumbleSpatialPosition(t, sides, launch, bounds).z
          maxZ = Math.max(maxZ, z)
          minZ = Math.min(minZ, z)
        }
        for (let t = 0; t <= duration; t += 6) {
          const z = sampleThrowSpatialLanding(plan, t).z
          maxZ = Math.max(maxZ, z)
          minZ = Math.min(minZ, z)
        }
        total += 1
        thresholds.forEach((threshold, ti) => {
          weakest[ti].toward = Math.min(weakest[ti].toward, maxZ)
          weakest[ti].away = Math.min(weakest[ti].away, Math.abs(minZ))
          if (maxZ < threshold) {
            counts[ti].noToward += 1
            console.log(`FAIL toward entropy=${entropy.toFixed(3)} response=${responseAt} maxZ=${maxZ.toFixed(4)} minZ=${minZ.toFixed(4)} duration=${duration.toFixed(0)}`)
          }
          if (minZ > -threshold) {
            counts[ti].noAway += 1
            console.log(`FAIL away entropy=${entropy.toFixed(3)} response=${responseAt} maxZ=${maxZ.toFixed(4)} minZ=${minZ.toFixed(4)} duration=${duration.toFixed(0)}`)
          }
        })
      }
    }
    thresholds.forEach((threshold, ti) => {
      console.log(
        `threshold=${threshold} flights=${total} noToward=${counts[ti].noToward} (${((counts[ti].noToward / total) * 100).toFixed(2)}%) noAway=${counts[ti].noAway} (${((counts[ti].noAway / total) * 100).toFixed(2)}%) weakestToward=${weakest[ti].toward.toFixed(4)} weakestAway=${weakest[ti].away.toFixed(4)}`,
      )
    })
    expect(true).toBe(true)
  })
})
