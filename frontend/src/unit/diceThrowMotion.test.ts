/**
 * Issue #7234: one continuous pointer-seeded throw from the activation pose to
 * the authoritative face. Same launch context reproduces the path; different
 * pointer/entropy varies intermediate poses with the same winner; the landing
 * is a visible monotone deceleration that carries the tumble momentum and
 * settles exactly on the commanded face.
 */
import { describe, expect, it } from 'vitest'
import {
  MIN_THROW_LANDING_ARC,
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
  type ThrowLanding,
} from '../components/diceMotion'
import { mixRollLaunchSeed } from '../components/diceTypes'
import type { FaceRotation } from '../components/diceProjection'

const SUPPORTED_SIDES = [2, 4, 6, 8, 10, 12, 20, 30, 50, 100] as const
const IDENTITY: Quat = quatFromEuler({ x: 0, y: 0, z: 0 })

function conj([x, y, z, w]: Quat): Quat {
  return [-x, -y, -z, w]
}

function dot(a: Quat, b: Quat): number {
  return a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3]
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

function signedStep(previous: Quat, next: Quat, landing: ThrowLanding): number {
  const raw = quatMul(next, conj(previous))
  const delta: Quat = raw[3] < 0 ? [-raw[0], -raw[1], -raw[2], -raw[3]] : raw
  const alongAxis = delta[0] * landing.axis.x + delta[1] * landing.axis.y + delta[2] * landing.axis.z
  return 2 * Math.atan2(alongAxis, delta[3])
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

  it('continues the tumble direction with a visible monotone arc, then settles exactly on every target', () => {
    const targets: FaceRotation[] = [
      { x: 0, y: 0, z: 0 },
      { x: Math.PI, y: 0, z: 0 },
      { x: 0.6, y: 1.1, z: -0.3 },
      { x: -2.4, y: 0.2, z: 2.9 },
    ]
    const arrivals: Quat[] = [
      IDENTITY,
      quatFromEuler({ x: 0.4, y: -0.7, z: 0.25 }),
    ]
    const speeds = [0, getThrowCruiseSpeed(mixRollLaunchSeed(0.4, 0.6, 42))]
    const steps = 120

    for (const sides of SUPPORTED_SIDES) {
      const tumbleAxis = getThrowAxis(mixRollLaunchSeed(0.4, 0.6, 42), sides)
      const unitTumble = normalize(tumbleAxis)
      for (const target of targets) {
        // Include the arrival pose equal to the target (a landing on the
        // starting face must still visibly continue rather than freeze).
        const fromPoses = [...arrivals, quatFromEuler(target)]
        for (const from of fromPoses) {
          for (const speed of speeds) {
            const landing = beginThrowLanding(from, target, speed, tumbleAxis)
            expect(landing.angle).toBeGreaterThanOrEqual(MIN_THROW_LANDING_ARC)
            const aligned = landing.axis.x * unitTumble.x + landing.axis.y * unitTumble.y + landing.axis.z * unitTumble.z
            expect(aligned).toBeGreaterThan(-1e-9)
            if (quatAngleBetween(from, quatFromEuler(target)) < 1e-6) {
              expect(landing.angle).toBeGreaterThanOrEqual(2 * Math.PI - 1e-9)
            }

            expect(getThrowLandingRotation(landing, target, 1)).toEqual(target)
            const startQuat = quatFromEuler(getThrowLandingRotation(landing, target, 0))
            expect(quatAngleBetween(startQuat, from)).toBeLessThan(1e-6)

            let previous = startQuat
            let firstStep = 0
            let middleStep = 0
            let lastStep = 0
            for (let index = 1; index <= steps; index += 1) {
              const pose = getThrowLandingRotation(landing, target, index / steps)
              const next = quatFromEuler(pose)
              const delta = signedStep(previous, next, landing)
              expect(delta).toBeGreaterThanOrEqual(-1e-7)
              // Continuous path: no step jumps across a large angle.
              expect(quatAngleBetween(previous, next)).toBeLessThan(0.4)
              if (index === 1) firstStep = delta
              if (index === steps / 2) middleStep = delta
              if (index === steps) lastStep = delta
              previous = next
            }
            const stepMs = SPIN_DURATION_MS / steps
            if (speed === 0) {
              // Fast response: starts from rest and accelerates then decelerates.
              expect(firstStep).toBeLessThan(middleStep)
              expect(lastStep).toBeLessThan(middleStep)
              expect(lastStep).toBeLessThan(0.05)
            } else {
              // Delayed response: carries the incoming tumble speed and decelerates.
              expect(firstStep / stepMs).toBeCloseTo(speed, 2)
              expect(lastStep).toBeLessThan(firstStep)
              expect(lastStep).toBeLessThan(0.05)
            }
          }
        }
      }
    }
  })
})
