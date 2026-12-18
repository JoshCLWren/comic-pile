import { describe, expect, it } from 'vitest'
import * as THREE from 'three'
import { SPIN_DURATION_MS, getSettledFaceRotation } from '../components/diceMotion'
import {
  createDiceLaunchContext,
  createThrowLanding,
  eulerFromQuaternion,
  getThrowInitialVelocity,
  getThrowTumbleAngularAcceleration,
  getThrowTumbleAngularVelocity,
  getThrowTumbleQuaternion,
  getThrowTumbleRotationVector,
  MIN_THROW_LANDING_MS,
  quaternionAngleBetween,
  quaternionConjugate,
  quaternionFromEuler,
  quaternionLog,
  quaternionMultiply,
  resolveThrowLandingDuration,
  sampleThrowLandingQuaternion,
  type Quaternion,
  type RotationVector,
} from '../components/diceThrowMotion'
import type { FaceRotation } from '../components/diceProjection'

const START: FaceRotation = { x: 0.3, y: -0.2, z: 0.1 }
const GOAL: FaceRotation = { x: 0.4, y: 1.1, z: -0.3 }
const DURATION = SPIN_DURATION_MS

function velocityBetween(a: Quaternion, b: Quaternion, dt: number): RotationVector {
  const delta = quaternionLog(quaternionMultiply(b, quaternionConjugate(a)))
  return { x: delta.x / dt, y: delta.y / dt, z: delta.z / dt }
}

function magnitude(v: RotationVector): number {
  return Math.hypot(v.x, v.y, v.z)
}

function landingAt(
  launch: ReturnType<typeof createDiceLaunchContext>,
  delayMs: number,
  goal: FaceRotation = GOAL,
) {
  const start = quaternionFromEuler(START)
  const base = quaternionFromEuler(START)
  const initialVelocity = getThrowInitialVelocity(6, launch)
  const tumble = getThrowTumbleQuaternion(delayMs, 6, base, launch, initialVelocity)
  const velocity = getThrowTumbleAngularVelocity(delayMs, 6, base, launch, initialVelocity)
  const acceleration = getThrowTumbleAngularAcceleration(delayMs, 6, base, launch, initialVelocity)
  const plan = createThrowLanding(tumble, goal, velocity, DURATION, 6, launch, acceleration)
  return { start, tumble, velocity, acceleration, plan }
}

describe('seeded throw launch context (#7234)', () => {
  it('normalizes coordinates and mixes pointer position with fresh entropy', () => {
    const same = createDiceLaunchContext(0.25, -0.5, 0.125)
    expect(same).toEqual(createDiceLaunchContext(0.25, -0.5, 0.125))
    expect(same.x).toBe(0.25)
    expect(same.y).toBe(-0.5)
    expect(createDiceLaunchContext(0.25, -0.5, 0.875).seed).not.toBe(same.seed)
    expect(createDiceLaunchContext(-0.75, 0.4, 0.125).seed).not.toBe(same.seed)
    expect(createDiceLaunchContext(4, -9, 0.125)).toMatchObject({ x: 1, y: -1 })
    expect(createDiceLaunchContext(Number.NaN, Number.POSITIVE_INFINITY, 0.125))
      .toMatchObject({ x: 0, y: 0 })
    expect(createDiceLaunchContext(0, 0, 0.5)).toMatchObject({ x: 0, y: 0 })
  })

  it('reproduces the same path for the same seed and varies intermediate poses for different launches', () => {
    const launchA = createDiceLaunchContext(0.2, -0.4, 0.11)
    const launchB = createDiceLaunchContext(-0.6, 0.7, 0.11)
    const launchC = createDiceLaunchContext(0.2, -0.4, 0.83)
    const times = [0, 16, 120, 420, 900]
    const path = (launch: typeof launchA) => times.map((time) =>
      getThrowTumbleQuaternion(time, 6, START, launch))
    const a1 = path(launchA)
    const a2 = path(launchA)
    const b = path(launchB)
    const c = path(launchC)
    expect(a1).toEqual(a2)
    expect(quaternionAngleBetween(a1[2], b[2])).toBeGreaterThan(1e-3)
    expect(quaternionAngleBetween(a1[2], c[2])).toBeGreaterThan(1e-3)

    const landingA = landingAt(launchA, 160)
    const landingB = landingAt(launchB, 160)
    const landingC = landingAt(launchC, 160)
    const midA = sampleThrowLandingQuaternion(landingA.plan, DURATION * 0.4)
    const midB = sampleThrowLandingQuaternion(landingB.plan, DURATION * 0.4)
    const midC = sampleThrowLandingQuaternion(landingC.plan, DURATION * 0.4)
    expect(quaternionAngleBetween(midA, midB)).toBeGreaterThan(1e-3)
    expect(quaternionAngleBetween(midA, midC)).toBeGreaterThan(1e-3)
    const goal = quaternionFromEuler(GOAL)
    expect(quaternionAngleBetween(sampleThrowLandingQuaternion(landingA.plan, DURATION), goal)).toBeLessThan(1e-6)
    expect(quaternionAngleBetween(sampleThrowLandingQuaternion(landingB.plan, DURATION), goal)).toBeLessThan(1e-6)
    expect(quaternionAngleBetween(sampleThrowLandingQuaternion(landingC.plan, DURATION), goal)).toBeLessThan(1e-6)
  })

  it('accelerates during the in-flight throw and decelerates to rest on the target', () => {
    const launch = createDiceLaunchContext(0.1, 0.2, 0.37)
    const base = quaternionFromEuler(START)
    const initialVelocity = getThrowInitialVelocity(6, launch)
    const speedAt = (time: number) => magnitude(
      getThrowTumbleAngularVelocity(time, 6, base, launch, initialVelocity),
    )
    expect(speedAt(16)).toBeGreaterThan(0)
    expect(speedAt(180)).toBeGreaterThan(speedAt(16))
    expect(speedAt(260)).toBeGreaterThan(speedAt(16))
    expect(speedAt(600)).toBeCloseTo(speedAt(260), 1)

    const { plan } = landingAt(launch, 180)
    const landingSpeed = (time: number) => magnitude(velocityBetween(
      sampleThrowLandingQuaternion(plan, time),
      sampleThrowLandingQuaternion(plan, time + 1),
      1,
    ))
    const startSpeed = landingSpeed(0)
    const lateSpeed = landingSpeed(DURATION * 0.9)
    expect(startSpeed).toBeGreaterThan(0)
    expect(lateSpeed).toBeLessThan(startSpeed)
    expect(landingSpeed(DURATION - 1)).toBeLessThan(0.002)
  })

  it('keeps pose and angular velocity continuous across fast and delayed responses', () => {
    const launch = createDiceLaunchContext(-0.3, 0.6, 0.42)
    const base = quaternionFromEuler(START)
    const initialVelocity = getThrowInitialVelocity(6, launch)
    for (const delay of [0, 16, 80, 240, 700, 1100]) {
      const tumblePose = getThrowTumbleQuaternion(delay, 6, base, launch, initialVelocity)
      const tumbleVelocity = getThrowTumbleAngularVelocity(delay, 6, base, launch, initialVelocity)
      const tumbleAcceleration = getThrowTumbleAngularAcceleration(delay, 6, base, launch, initialVelocity)
      const duration = resolveThrowLandingDuration(
        DURATION - delay, tumblePose, GOAL, tumbleVelocity, 6, launch, tumbleAcceleration,
      )
      if (delay + MIN_THROW_LANDING_MS <= DURATION) {
        expect(duration).toBe(DURATION - delay)
      } else {
        expect(duration).toBeGreaterThanOrEqual(MIN_THROW_LANDING_MS)
        expect(duration).toBeLessThan(DURATION)
      }
      const plan = createThrowLanding(tumblePose, GOAL, tumbleVelocity, duration, 6, launch, tumbleAcceleration)
      expect(quaternionAngleBetween(plan.start, tumblePose)).toBeLessThan(1e-6)
      expect(quaternionAngleBetween(sampleThrowLandingQuaternion(plan, 0), tumblePose)).toBeLessThan(1e-6)

      const landingVelocity = velocityBetween(
        sampleThrowLandingQuaternion(plan, 0),
        sampleThrowLandingQuaternion(plan, 1),
        1,
      )
      expect(magnitude({
        x: landingVelocity.x - tumbleVelocity.x,
        y: landingVelocity.y - tumbleVelocity.y,
        z: landingVelocity.z - tumbleVelocity.z,
      })).toBeLessThan(0.002)

      const before = sampleThrowLandingQuaternion(plan, duration * 0.5 - 1)
      const after = sampleThrowLandingQuaternion(plan, duration * 0.5 + 1)
      expect(quaternionAngleBetween(before, after)).toBeLessThan(0.08)
      expect(quaternionAngleBetween(
        sampleThrowLandingQuaternion(plan, duration),
        quaternionFromEuler(GOAL),
      )).toBeLessThan(1e-6)
      // The last interpolated sample is already upright: no visible last-frame correction.
      expect(quaternionAngleBetween(
        sampleThrowLandingQuaternion(plan, duration - 1),
        quaternionFromEuler(GOAL),
      )).toBeLessThan(0.002)
    }
  })

  it('uses the launch remaining budget for prompt responses and bounds late landings', () => {
    const launch = createDiceLaunchContext(0.15, -0.35, 0.27)
    const base = quaternionFromEuler(START)
    const initialVelocity = getThrowInitialVelocity(6, launch)
    for (const remaining of [DURATION, 400, 300, 250, MIN_THROW_LANDING_MS]) {
      const start = getThrowTumbleQuaternion(40, 6, base, launch, initialVelocity)
      const velocity = getThrowTumbleAngularVelocity(40, 6, base, launch, initialVelocity)
      const acceleration = getThrowTumbleAngularAcceleration(40, 6, base, launch, initialVelocity)
      expect(resolveThrowLandingDuration(
        remaining, start, GOAL, velocity, 6, launch, acceleration,
      )).toBe(remaining)
    }
    for (const remaining of [MIN_THROW_LANDING_MS - 1, 0, -80]) {
      const delay = DURATION - remaining
      const start = getThrowTumbleQuaternion(delay, 6, base, launch, initialVelocity)
      const velocity = getThrowTumbleAngularVelocity(delay, 6, base, launch, initialVelocity)
      const acceleration = getThrowTumbleAngularAcceleration(delay, 6, base, launch, initialVelocity)
      const duration = resolveThrowLandingDuration(
        remaining, start, GOAL, velocity, 6, launch, acceleration,
      )
      expect(duration).toBeGreaterThanOrEqual(MIN_THROW_LANDING_MS)
      expect(duration).toBeLessThan(DURATION)
      expect(duration).toBeGreaterThan(remaining)
      const plan = createThrowLanding(start, GOAL, velocity, duration, 6, launch, acceleration)
      expect(quaternionAngleBetween(sampleThrowLandingQuaternion(plan, 0), start)).toBeLessThan(1e-6)
      expect(quaternionAngleBetween(sampleThrowLandingQuaternion(plan, duration), quaternionFromEuler(GOAL))).toBeLessThan(1e-6)
    }
  })

  it('never restarts a full envelope when a late landing cannot meet the peak-speed bound', () => {
    const launch = createDiceLaunchContext(0.15, -0.35, 0.27)
    const start = quaternionFromEuler(START)
    const goal = quaternionFromEuler(GOAL)
    const delta = quaternionLog(quaternionMultiply(goal, quaternionConjugate(start)))
    const theta = magnitude(delta)
    const axis = { x: delta.x / theta, y: delta.y / theta, z: delta.z / theta }
    // A handoff velocity aligned with the landing axis drives the winding bound
    // past the envelope, so the peak-speed bound cannot be met within 500 ms.
    const velocity = { x: axis.x * 0.05, y: axis.y * 0.05, z: axis.z * 0.05 }
    const duration = resolveThrowLandingDuration(-100, start, GOAL, velocity, 6, launch)
    expect(duration).toBeGreaterThanOrEqual(MIN_THROW_LANDING_MS)
    expect(duration).toBeLessThan(DURATION)
  })

  it('lands smoothly when the launch pose is already near the winning face', () => {
    const launch = createDiceLaunchContext(-0.2, 0.3, 0.55)
    const goal = { x: 0.4, y: 1.1, z: -0.3 }
    const start = quaternionFromEuler({ x: goal.x + 0.0005, y: goal.y - 0.0004, z: goal.z + 0.0003 })
    const velocity = getThrowInitialVelocity(6, launch)
    const duration = resolveThrowLandingDuration(360, start, goal, velocity, 6, launch)
    expect(duration).toBe(360)
    const plan = createThrowLanding(start, goal, velocity, duration, 6, launch)
    expect(magnitude(plan.totalRotation)).toBeGreaterThan(Math.PI)
    expect(quaternionAngleBetween(sampleThrowLandingQuaternion(plan, duration), quaternionFromEuler(goal))).toBeLessThan(1e-6)
    expect(quaternionAngleBetween(
      sampleThrowLandingQuaternion(plan, duration - 1),
      quaternionFromEuler(goal),
    )).toBeLessThan(0.002)
  })

  it('settles exactly upright on every supported solid and face', () => {
    const launch = createDiceLaunchContext(0.4, -0.1, 0.73)
    for (const sides of [2, 4, 6, 8, 10, 12, 20] as const) {
      const normals = new Map<number, THREE.Vector3>()
      for (let face = 1; face <= sides; face++) {
        const angle = (face / sides) * Math.PI * 2
        const tilt = ((face % 3) - 1) * 0.6
        normals.set(face, new THREE.Vector3(
          Math.cos(angle) * Math.cos(tilt),
          Math.sin(angle) * Math.cos(tilt),
          Math.sin(tilt),
        ).normalize())
      }
      for (const face of [1, Math.max(1, Math.floor(sides / 2)), sides]) {
        const goal = getSettledFaceRotation(face, sides, normals)
        const plan = createThrowLanding(
          quaternionFromEuler(START),
          goal,
          getThrowInitialVelocity(sides, launch),
          DURATION,
          sides,
          launch,
        )
        const settled = sampleThrowLandingQuaternion(plan, DURATION)
        expect(quaternionAngleBetween(settled, quaternionFromEuler(goal))).toBeLessThan(1e-6)
        expect(quaternionAngleBetween(plan.goal, quaternionFromEuler(goal))).toBeLessThan(1e-6)
        expect(plan.goalEuler).toEqual(goal)
      }
    }
  })

  it('keeps the d2 coin flip on its single x axis', () => {
    const launch = createDiceLaunchContext(0.2, 0.3, 0.61)
    const base = quaternionFromEuler({ x: 0, y: 0, z: 0 })
    for (const time of [0, 16, 200, 600]) {
      const euler = eulerFromQuaternion(getThrowTumbleQuaternion(time, 2, base, launch))
      expect(euler.y).toBeCloseTo(0, 8)
      expect(euler.z).toBeCloseTo(0, 8)
    }
    const plan = createThrowLanding(
      base,
      { x: Math.PI, y: 0, z: 0 },
      getThrowInitialVelocity(2, launch),
      DURATION,
      2,
      launch,
    )
    for (const fraction of [0, 0.25, 0.5, 0.75, 1]) {
      const euler = eulerFromQuaternion(sampleThrowLandingQuaternion(plan, DURATION * fraction))
      expect(euler.y).toBeCloseTo(0, 8)
      expect(euler.z).toBeCloseTo(0, 8)
    }
  })

  it('does not reverse direction when landing back on the starting face', () => {
    const launch = createDiceLaunchContext(0.5, -0.5, 0.19)
    const start = quaternionFromEuler(START)
    const velocity = getThrowInitialVelocity(6, launch)
    const plan = createThrowLanding(start, START, velocity, DURATION, 6, launch)
    const axisLength = magnitude(plan.totalRotation)
    const axis = {
      x: plan.totalRotation.x / axisLength,
      y: plan.totalRotation.y / axisLength,
      z: plan.totalRotation.z / axisLength,
    }
    let previous = sampleThrowLandingQuaternion(plan, 0)
    let total = 0
    for (let step = 1; step <= 40; step++) {
      const q = sampleThrowLandingQuaternion(plan, DURATION * step / 40)
      const delta = quaternionLog(quaternionMultiply(q, quaternionConjugate(previous)))
      const projection = delta.x * axis.x + delta.y * axis.y + delta.z * axis.z
      expect(projection).toBeGreaterThanOrEqual(-1e-6)
      total += projection
      previous = q
    }
    expect(total).toBeGreaterThan(0)
  })

  it('varies the throw direction with the launch seed', () => {
    const a = getThrowTumbleRotationVector(400, 6, createDiceLaunchContext(0.2, 0.1, 0.2))
    const b = getThrowTumbleRotationVector(400, 6, createDiceLaunchContext(-0.8, -0.7, 0.9))
    expect(magnitude({ x: a.x - b.x, y: a.y - b.y, z: a.z - b.z })).toBeGreaterThan(0.1)
  })
})
