import { describe, expect, it } from 'vitest'
import { SPIN_DURATION_MS } from '../components/diceMotion'
import {
  MIN_THROW_LANDING_MS,
  createDiceLaunchContext,
  type RotationVector,
} from '../components/diceThrowMotion'
import {
  THROW_CONTACT_PROGRESS,
  computeThrowSpatialBounds,
  impactAngularTime,
  createThrowSpatialLanding,
  getThrowTumbleSpatialPosition,
  getThrowTumbleSpatialVelocity,
  sampleThrowSpatialLanding,
  throwFloorAt,
  type ThrowSpatialBounds,
} from '../components/diceThrowSpatial'
import type { DiceLaunchContext } from '../components/diceTypes'

const LAUNCHES: DiceLaunchContext[] = [
  { x: 0.2, y: -0.4, seed: 0x12345678 },
  { x: -0.7, y: 0.6, seed: 0x87654321 },
  { x: 0, y: 0, seed: 0x51ed270b },
]
const SIDES = [2, 4, 6, 8, 10, 12, 20] as const
const HERO_CAMERA: Record<(typeof SIDES)[number], number> = {
  2: 2.55, 4: 2.55, 6: 3.99, 8: 2.55, 10: 2.7, 12: 2.8, 20: 2.65,
}
const RADIUS: Record<(typeof SIDES)[number], number> = {
  2: 0.96, 4: 1, 6: 1.56, 8: 1, 10: 1.01, 12: 1, 20: 1,
}

function boundsFor(sides: (typeof SIDES)[number], aspect = 1): ThrowSpatialBounds {
  return computeThrowSpatialBounds(RADIUS[sides], HERO_CAMERA[sides], aspect)
}

function magnitude(v: RotationVector): number {
  return Math.hypot(v.x, v.y, v.z)
}

describe('denomination-aware spatial throw launch (#7364)', () => {
  it('bounds travel inside the stage for every denomination and aspect', () => {
    for (const sides of SIDES) {
      for (const aspect of [0.6, 1, 1.6]) {
        const bounds = boundsFor(sides, aspect)
        expect(bounds.x).toBeGreaterThan(0)
        expect(bounds.y).toBeGreaterThan(0)
        expect(bounds.zNear).toBeGreaterThan(0)
        expect(bounds.zFar).toBeGreaterThan(0)
        expect(bounds.zNear).toBeLessThanOrEqual(bounds.x / aspect + 1e-9)
      }
    }
    const near = computeThrowSpatialBounds(1, 4, 1)
    const far = computeThrowSpatialBounds(1, 8, 1)
    expect(far.y).toBeGreaterThan(near.y)
  })

  it('uses the seeded launch context and varies the path between seeds', () => {
    for (const sides of SIDES) {
      const bounds = boundsFor(sides)
      const a = LAUNCHES[0]
      const b = LAUNCHES[1]
      const pathA = [16, 120, 250, 400].map((t) => getThrowTumbleSpatialPosition(t, sides, a, bounds))
      const pathA2 = [16, 120, 250, 400].map((t) => getThrowTumbleSpatialPosition(t, sides, a, bounds))
      const pathB = [16, 120, 250, 400].map((t) => getThrowTumbleSpatialPosition(t, sides, b, bounds))
      expect(pathA).toEqual(pathA2)
      expect(pathA.some((p, i) => magnitude({
        x: p.x - pathB[i].x, y: p.y - pathB[i].y, z: p.z - pathB[i].z,
      }) > 0.005)).toBe(true)
    }
  })

  it('samples a bounded 500 ms throw with lateral, vertical, depth and damped rebound', () => {
    for (const sides of SIDES) {
      for (const launch of LAUNCHES) {
        const bounds = boundsFor(sides)
        const velocity = getThrowTumbleSpatialVelocity(0, sides, launch, bounds)
        const plan = createThrowSpatialLanding(
          { x: 0, y: 0, z: 0 }, velocity, SPIN_DURATION_MS, sides, launch, bounds,
        )
        const samples: RotationVector[] = []
        for (let t = 0; t <= SPIN_DURATION_MS; t += 2) {
          samples.push(sampleThrowSpatialLanding(plan, t))
        }
        expect(samples[0]).toEqual({ x: 0, y: 0, z: 0 })
        expect(sampleThrowSpatialLanding(plan, SPIN_DURATION_MS)).toEqual({ x: 0, y: 0, z: 0 })
        const maxX = Math.max(...samples.map((p) => Math.abs(p.x)))
        const maxY = Math.max(...samples.map((p) => Math.abs(p.y)))
        const maxZ = Math.max(...samples.map((p) => p.z))
        const minZ = Math.min(...samples.map((p) => p.z))
        expect(maxX).toBeGreaterThan(bounds.x * 0.1)
        expect(maxY).toBeGreaterThan(bounds.y * 0.08)
        expect(maxZ).toBeGreaterThan(0)
        expect(minZ).toBeLessThan(0)
        for (const p of samples) {
          expect(Math.abs(p.x)).toBeLessThanOrEqual(bounds.x + 1e-9)
          // Up to the room that holds at every depth, and down to the table
          // line that the bounding sphere allows at this frame's depth (#7414).
          expect(p.y).toBeLessThanOrEqual(bounds.y + 1e-9)
          expect(p.y).toBeGreaterThanOrEqual(-throwFloorAt(bounds, p.z) - 1e-9)
          expect(p.z).toBeGreaterThanOrEqual(-bounds.zFar - 1e-9)
          expect(p.z).toBeLessThanOrEqual(bounds.zNear + 1e-9)
        }
        // Damped vertical rebound: alternating lobes with a smaller positive rebound.
        const lobes: number[] = []
        for (let i = 1; i < samples.length - 1; i += 1) {
          if (samples[i].y > samples[i - 1].y && samples[i].y >= samples[i + 1].y) {
            lobes.push(samples[i].y)
          }
        }
        const rebounds = lobes.filter((v) => v > 0.001)
        expect(rebounds.length).toBeGreaterThanOrEqual(1)
        expect(Math.max(...samples.map((p) => p.y))).toBeGreaterThan(0)
        let maxStep = 0
        for (let i = 1; i < samples.length; i += 1) {
          maxStep = Math.max(maxStep, magnitude({
            x: samples[i].x - samples[i - 1].x,
            y: samples[i].y - samples[i - 1].y,
            z: samples[i].z - samples[i - 1].z,
          }))
        }
        // SAFETY: the sampling loop always pushes at least two points (t = 0..500 by 2).
        const last = samples.at(-1) as RotationVector
        // SAFETY: the sampling loop always pushes at least two points (t = 0..500 by 2).
        const before = samples.at(-2) as RotationVector
        expect(magnitude({
          x: last.x - before.x, y: last.y - before.y, z: last.z - before.z,
        })).toBeLessThan(maxStep * 0.25)
      }
    }
  })

  it('leaves the landing clock endpoints and handoff intact while slowing the angular tail', () => {
    const duration = 380
    expect(impactAngularTime(0, duration)).toBe(0)
    expect(impactAngularTime(1, duration)).toBeCloseTo(1, 4)
    expect(impactAngularTime(duration, duration)).toBe(duration)
    expect(impactAngularTime(duration * 0.6, duration)).toBeGreaterThan(duration * 0.6)
    const angularTail = impactAngularTime(duration, duration) - impactAngularTime(duration - 10, duration)
    expect(angularTail).toBeLessThan(5)
    for (let elapsed = 1; elapsed <= duration; elapsed++) {
      expect(impactAngularTime(elapsed, duration)).toBeGreaterThan(impactAngularTime(elapsed - 1, duration))
    }
  })

  it('slows the turn at the strike and again into the settle (#7414)', () => {
    for (const duration of [120, 208, 380]) {
      const contact = duration * THROW_CONTACT_PROGRESS
      const rate = (at: number) => (impactAngularTime(at + 0.5, duration) - impactAngularTime(at - 0.5, duration))
      // Half the turn is done at the strike, then the rate drops and keeps falling.
      expect(impactAngularTime(contact, duration) / duration).toBeCloseTo(0.5, 9)
      expect(rate(contact + 1)).toBeLessThan(0.8 * rate(contact - 1))
      expect(rate(duration - 1)).toBeLessThan(0.3 * rate(contact - 1))
    }
  })

  it('strikes the lower travel boundary, reverses immediately, then makes a smaller final movement', () => {
    for (const sides of SIDES) {
      const bounds = boundsFor(sides)
      for (const launch of LAUNCHES) {
        const delay = 120
        const duration = SPIN_DURATION_MS - delay
        const plan = createThrowSpatialLanding(
          getThrowTumbleSpatialPosition(delay, sides, launch, bounds),
          getThrowTumbleSpatialVelocity(delay, sides, launch, bounds),
          duration, sides, launch, bounds,
        )
        const height = (fraction: number) => sampleThrowSpatialLanding(plan, duration * fraction).y
        const contact = height(0.42)
        // The die strikes the table line at the contact depth, which is at
        // least the room that holds at every depth (#7414).
        expect(plan.floor).toBeCloseTo(throwFloorAt(bounds, plan.contactDepth), 12)
        expect(plan.floor).toBeGreaterThanOrEqual(bounds.y - 1e-12)
        expect(contact).toBeCloseTo(-plan.floor, 8)
        expect(height(0.38) - contact).toBeGreaterThan(0.12 * bounds.y)
        expect(height(0.46) - contact).toBeGreaterThan(0.12 * bounds.y)
        const apex = height(0.70)
        expect(apex).toBeGreaterThan(0.30 * bounds.y)
        expect(height(0.85)).toBeLessThan(apex)
        expect(height(0.98)).toBeLessThan(0.02 * apex)
        expect(height(1)).toBe(0)
      }
    }
  })

  it('keeps a meaningful toward-and-away depth swing for every seed and response time', () => {
    // The anchored depth swing maps its seeded phase away from the sine
    // extremes and reverses inside the flight, so no seed produces a planar
    // (depth-collapsed) throw and the die always travels toward AND away
    // from the camera (#7364 acceptance). d6 has the tightest stage room of
    // the ladder, so it bounds the worst case for every denomination.
    const sides = 6
    const bounds = boundsFor(sides)
    for (let index = 0; index < 16; index += 1) {
      const entropy = (index + 0.5) / 16
      const launch = createDiceLaunchContext(0, 0, entropy)
      for (const responseAt of [60, 120, 250, 400]) {
        const start = getThrowTumbleSpatialPosition(responseAt, sides, launch, bounds)
        const velocity = getThrowTumbleSpatialVelocity(responseAt, sides, launch, bounds)
        const remaining = SPIN_DURATION_MS - responseAt
        const duration = remaining >= MIN_THROW_LANDING_MS ? remaining : MIN_THROW_LANDING_MS
        const plan = createThrowSpatialLanding(start, velocity, duration, sides, launch, bounds)
        const trace: number[] = []
        for (let t = 0; t <= responseAt; t += 4) {
          trace.push(getThrowTumbleSpatialPosition(t, sides, launch, bounds).z)
        }
        for (let t = 0; t <= duration; t += 4) {
          trace.push(sampleThrowSpatialLanding(plan, t).z)
        }
        const maxZ = Math.max(...trace)
        const minZ = Math.min(...trace)
        // Nontrivial depth range for the complete flight.
        expect(maxZ - minZ, `entropy=${entropy} response=${responseAt}`).toBeGreaterThan(0.04)
        // A genuine direction reversal after the first depth extremum: the
        // flight moves toward and away, not a one-sided dolly.
        let reversal = 0
        for (let k = 1; k < trace.length - 1; k += 1) {
          if ((trace[k] - trace[k - 1]) * (trace[k + 1] - trace[k]) <= 0) {
            const after = trace.slice(k)
            reversal = Math.max(...after) - Math.min(...after)
            break
          }
        }
        expect(reversal, `entropy=${entropy} response=${responseAt}`).toBeGreaterThan(0.04)
        // Responses from 100 ms on cross both depth signs outright.
        if (responseAt >= 100) {
          expect(maxZ, `entropy=${entropy} response=${responseAt}`).toBeGreaterThan(0.005)
          expect(minZ, `entropy=${entropy} response=${responseAt}`).toBeLessThan(-0.005)
        }
      }
    }
  })

  it('lands from the exact in-flight position and velocity for prompt and late responses', () => {
    for (const sides of SIDES) {
      const bounds = boundsFor(sides)
      const launch = LAUNCHES[0]
      for (const delay of [0, 16, 100, 250, 380, 480, 700]) {
        const start = getThrowTumbleSpatialPosition(delay, sides, launch, bounds)
        const velocity = getThrowTumbleSpatialVelocity(delay, sides, launch, bounds)
        const remaining = SPIN_DURATION_MS - delay
        const duration = remaining >= MIN_THROW_LANDING_MS ? remaining : MIN_THROW_LANDING_MS
        const plan = createThrowSpatialLanding(
          start, velocity, duration, sides, launch, bounds,
        )
        const first = sampleThrowSpatialLanding(plan, 0)
        expect(magnitude({
          x: first.x - start.x, y: first.y - start.y, z: first.z - start.z,
        })).toBeLessThan(1e-9)
        const next = sampleThrowSpatialLanding(plan, 0.25)
        const measured = {
          x: (next.x - first.x) / 0.25,
          y: (next.y - first.y) / 0.25,
          z: (next.z - first.z) / 0.25,
        }
        expect(magnitude({
          x: measured.x - velocity.x, y: measured.y - velocity.y, z: measured.z - velocity.z,
        })).toBeLessThan(0.02)
        expect(sampleThrowSpatialLanding(plan, duration)).toEqual({ x: 0, y: 0, z: 0 })
        const near = sampleThrowSpatialLanding(plan, duration - 0.25)
        expect(magnitude(near)).toBeLessThan(0.005)
      }
    }
  })
})
