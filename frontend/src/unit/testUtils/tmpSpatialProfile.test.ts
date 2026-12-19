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
    let minRange = Infinity
    let minReversal = Infinity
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
        // Direction reversal: after the first depth extremum the flight must
        // travel meaningfully the other way (the owner-visible "toward and
        // away" property, independent of offset-sign crossing).
        const trace: number[] = []
        for (let t = 0; t <= responseAt; t += 6) {
          trace.push(getThrowTumbleSpatialPosition(t, sides, launch, bounds).z)
        }
        for (let t = 0; t <= duration; t += 6) {
          trace.push(sampleThrowSpatialLanding(plan, t).z)
        }
        let extremumIndex = 0
        for (let i = 1; i < trace.length - 1; i += 1) {
          if ((trace[i] - trace[i - 1]) * (trace[i + 1] - trace[i]) <= 0) {
            extremumIndex = i
            break
          }
          extremumIndex = trace.length - 1
        }
        const after = trace.slice(extremumIndex)
        const reversal = extremumIndex < trace.length - 1
          ? Math.max(...after) - Math.min(...after)
          : 0
        minRange = Math.min(minRange, Math.max(...trace) - Math.min(...trace))
        minReversal = Math.min(minReversal, reversal)
        if (reversal < 0.02) {
          console.log(`FAIL reversal entropy=${entropy.toFixed(3)} response=${responseAt} reversal=${reversal.toFixed(4)} range=${(Math.max(...trace) - Math.min(...trace)).toFixed(4)}`)
        }
        thresholds.forEach((threshold, ti) => {
          weakest[ti].toward = Math.min(weakest[ti].toward, maxZ)
          weakest[ti].away = Math.min(weakest[ti].away, Math.abs(minZ))
          if (maxZ < threshold) counts[ti].noToward += 1
          if (minZ > -threshold) counts[ti].noAway += 1
        })
      }
    }
    thresholds.forEach((threshold, ti) => {
      console.log(
        `threshold=${threshold} flights=${total} noToward=${counts[ti].noToward} (${((counts[ti].noToward / total) * 100).toFixed(2)}%) noAway=${counts[ti].noAway} (${((counts[ti].noAway / total) * 100).toFixed(2)}%) weakestToward=${weakest[ti].toward.toFixed(4)} weakestAway=${weakest[ti].away.toFixed(4)} minRange=${minRange.toFixed(4)} minReversal=${minReversal.toFixed(4)}`,
      )
    })
    expect(true).toBe(true)
  })
})
