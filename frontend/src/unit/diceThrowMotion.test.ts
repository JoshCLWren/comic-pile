/**
 * Issue #7234: one continuous pointer-seeded throw from the activation pose to
 * the authoritative face. Same launch context reproduces the path; different
 * pointer/entropy varies intermediate poses with the same winner; the landing
 * is a visible monotone deceleration that carries the tumble momentum and
 * settles exactly on the commanded face.
 */
import { describe, expect, it } from 'vitest'
import {
  SPIN_DURATION_MS,
  beginThrowLanding,
  getThrowAxis,
  getThrowCruiseSpeed,
  getThrowLandingRotation,
  getThrowTumbleAngle,
  quatAngleBetween,
  quatAxisAngle,
  quatFromEuler,
  quatMul,
  quatToEuler,
  type Quat,
} from '../components/diceMotion'
import { mixRollLaunchSeed } from '../components/diceTypes'
import type { FaceRotation } from '../components/diceProjection'

const SUPPORTED_SIDES = [2, 4, 6, 8, 10, 12, 20, 30, 50, 100] as const
const IDENTITY: Quat = quatFromEuler({ x: 0, y: 0, z: 0 })

function conj([x, y, z, w]: Quat): Quat {
  return [-x, -y, -z, w]
}

function normalize(axis: { x: number; y: number; z: number }) {
  const length = Math.hypot(axis.x, axis.y, axis.z)
  return { x: axis.x / length, y: axis.y / length, z: axis.z / length }
}

function tumblePose(seed: number, sides: number, elapsedMs: number): FaceRotation {
  const axis = getThrowAxis(seed, sides)
  const cruise = getThrowCruiseSpeed(seed)
  const angle = getThrowTumbleAngle(elapsedMs, cruise, false)
  return quatToEuler(quatMul(quatAxisAngle(axis, angle), IDENTITY))
}

describe('continuous pointer-seeded throw (#7234)', () => {
  it('reproduces a seeded tumble path and varies it by pointer and entropy for the same winner', () => {
    const pointerA = mixRollLaunchSeed(0.1, 0.2, 9001)
    const pointerB = mixRollLaunchSeed(0.9, 0.8, 9001)
    const entropyB = mixRollLaunchSeed(0.1, 0.2, 9002)
    expect(pointerA).not.toBe(pointerB)
    expect(pointerA).not.toBe(entropyB)

    for (const sides of SUPPORTED_SIDES) {
      const sample = (seed: number) => [200, 640, 1100].map((elapsed) => tumblePose(seed, sides, elapsed))
      expect(sample(pointerA)).toEqual(sample(pointerA))
      expect(sample(pointerA)).not.toEqual(sample(pointerB))
      expect(sample(pointerA)).not.toEqual(sample(entropyB))
    }
  })

  function worldStep(previous: Quat, next: Quat): [number, number, number] {
    const raw = quatMul(next, conj(previous))
    const sign = raw[3] < 0 ? -1 : 1
    const length = Math.hypot(raw[0], raw[1], raw[2])
    const scale = length < 1e-12 ? 2 : 2 * Math.atan2(length, Math.abs(raw[3])) / length
    return [raw[0] * sign * scale, raw[1] * sign * scale, raw[2] * sign * scale]
  }

  it('carries the incoming world angular vector without a snap and settles exactly', () => {
    const from = quatFromEuler({ x: 0.4, y: -0.7, z: 0.25 })
    const target = { x: 0.6, y: 1.1, z: -0.3 }
    const deltaMs = 0.25
    const cruise = 0.008
    for (const sides of SUPPORTED_SIDES) {
      const axis = normalize(getThrowAxis(42, sides))
      const before = quatMul(quatAxisAngle(axis, -cruise * deltaMs), from)
      const landing = beginThrowLanding(from, target, cruise, axis)
      const next = quatFromEuler(getThrowLandingRotation(landing, target, deltaMs / SPIN_DURATION_MS))
      const incoming = worldStep(before, from)
      const outgoing = worldStep(from, next)
      expect(Math.hypot(...outgoing)).toBeGreaterThan(0)
      for (const index of [0, 1, 2] as const) {
        expect(outgoing[index] / deltaMs).toBeCloseTo(incoming[index] / deltaMs, 4)
      }
      const nearFinish = quatFromEuler(getThrowLandingRotation(landing, target, 1 - deltaMs / SPIN_DURATION_MS))
      expect(quatAngleBetween(nearFinish, quatFromEuler(target)) / deltaMs).toBeLessThan(0.0001)
      expect(getThrowLandingRotation(landing, target, 1)).toEqual(target)
    }
  })

  it('lands the aligned quarter-turn at cruise without adding a revolution or reversing', () => {
    const axis = { x: 1, y: 0, z: 0 }
    const target = { x: Math.PI / 2, y: 0, z: 0 }
    const landing = beginThrowLanding(IDENTITY, target, 0.008, axis)
    let previous = IDENTITY
    let travelled = 0
    for (let i = 1; i <= 120; i += 1) {
      const current = quatFromEuler(getThrowLandingRotation(landing, target, i / 120))
      const [signedX] = worldStep(previous, current)
      expect(signedX).toBeGreaterThanOrEqual(-1e-7)
      travelled += signedX
      previous = current
    }
    expect(travelled).toBeCloseTo(Math.PI / 2, 6)
    expect(getThrowLandingRotation(landing, target, 1)).toEqual(target)
  })

  it('steers a nearly perpendicular launch without taking a complementary revolution', () => {
    const target = { x: Math.PI / 30, y: 0, z: 0 }
    const landing = beginThrowLanding(IDENTITY, target, 0.008, normalize({ x: -0.01, y: 1, z: 0 }))
    expect(landing.angle).toBeCloseTo(Math.PI / 30, 6)
    expect(getThrowLandingRotation(landing, target, 1)).toEqual(target)
  })

  it('preserves the fixed coin axis, including a moving return to the same face', () => {
    const axis = { x: 1, y: 0, z: 0 }
    for (const expectedTravel of [Math.PI, 2 * Math.PI]) {
      const target = { x: expectedTravel === Math.PI ? Math.PI : 0, y: 0, z: 0 }
      const landing = beginThrowLanding(IDENTITY, target, 0.008, axis, true)
      let previous = IDENTITY
      let travelled = 0
      for (let i = 1; i <= 120; i += 1) {
        const current = quatFromEuler(getThrowLandingRotation(landing, target, i / 120))
        const [dx, dy, dz] = worldStep(previous, current)
        expect(dx).toBeGreaterThanOrEqual(-1e-7)
        expect(Math.hypot(dy, dz)).toBeLessThan(1e-7)
        travelled += dx
        previous = current
      }
      expect(travelled).toBeCloseTo(expectedTravel, 6)
    }
  })
})
