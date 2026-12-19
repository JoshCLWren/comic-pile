import { describe, expect, it } from 'vitest'
import {
  computeThrowSpatialBounds,
  createThrowSpatialLanding,
  getThrowTumbleSpatialPosition,
  getThrowTumbleSpatialVelocity,
  sampleThrowSpatialLanding,
} from '../../components/diceThrowSpatial'
import { createDiceLaunchContext } from '../../components/diceThrowMotion'

describe('p37', () => {
  it('profiles entropy 0.37', () => {
    const launch = createDiceLaunchContext(0, 0, 0.37)
    const bounds = computeThrowSpatialBounds(1.56, 4, 1)
    const sides = 6
    const responseAt = 144
    const start = getThrowTumbleSpatialPosition(responseAt, sides, launch, bounds)
    const velocity = getThrowTumbleSpatialVelocity(responseAt, sides, launch, bounds)
    const plan = createThrowSpatialLanding(start, velocity, 356, sides, launch, bounds)
    const trace: number[] = []
    for (let t = 0; t <= responseAt; t += 8) trace.push(getThrowTumbleSpatialPosition(t, sides, launch, bounds).z)
    for (let t = 0; t <= 356; t += 8) trace.push(sampleThrowSpatialLanding(plan, t).z)
    console.log('entropy 0.37: maxZ=' + Math.max(...trace).toFixed(4) + ' minZ=' + Math.min(...trace).toFixed(4) + ' range=' + (Math.max(...trace) - Math.min(...trace)).toFixed(4))
    expect(true).toBe(true)
  })
})
