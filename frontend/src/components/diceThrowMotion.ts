import type { DiceLaunchContext } from './diceTypes'
import type { FaceRotation } from './diceProjection'
import { SPIN_DURATION_MS } from './diceMotion'
import { pendingMotionClock } from './diceThrowPending'

/**
 * Continuous seeded throw motion (#7234). The launch context is created once
 * per accepted activation from normalized local pointer/touch coordinates plus
 * fresh entropy. It only shapes presentation; the authoritative winner still
 * comes from the Roll offer response.
 */
export interface Quaternion {
  x: number
  y: number
  z: number
  w: number
}

export interface RotationVector {
  x: number
  y: number
  z: number
}

export interface ThrowLandingPlan {
  start: Quaternion
  goal: Quaternion
  goalEuler: FaceRotation
  duration: number
  initialDelta: RotationVector
  initialAcceleration: RotationVector
  totalRotation: RotationVector
}

const ZERO_VECTOR: RotationVector = { x: 0, y: 0, z: 0 }
const THROW_ACCEL_MS = 220
/** Shortest late landing that still reads as continuous motion, not a snap. */
export const MIN_THROW_LANDING_MS = 120
/** Peak angular-speed budget for a late landing, in radians per ms. */
const THROW_LANDING_PEAK_SPEED = 0.03
/** Peak derivative of the quintic landing progress curve. */
const THROW_HERMITE_PEAK = 1.875

/** Deterministic seed -> [0, 1) values used only to shape the path (not per frame). */
function seedUnit(seed: number, salt: number): number {
  const x = Math.sin(seed * 127.1 + salt * 311.7) * 43758.5453123
  return x - Math.floor(x)
}

/** Throw seeds stay non-degenerate even when a caller supplies seed 0. */
function throwUnit(seed: number, salt: number): number {
  return seedUnit((seed + 0x9e3779b9) >>> 0, salt)
}

function mixSeed(seed: number, x: number, y: number): number {
  let hash = 2166136261
  hash = Math.imul(hash ^ (seed >>> 0), 16777619)
  hash = Math.imul(hash ^ x, 16777619)
  hash = Math.imul(hash ^ y, 16777619)
  hash ^= hash >>> 13
  hash = Math.imul(hash, 0x5bd1e995)
  hash ^= hash >>> 15
  return hash >>> 0
}

export function normalizeLaunchCoordinate(value: number): number {
  if (!Number.isFinite(value)) return 0
  return Math.max(-1, Math.min(1, value))
}

/**
 * Mix normalized local activation coordinates with fresh entropy into one
 * presentation-only seed. The seed never leaves the renderer or reaches the API.
 */
export function createDiceLaunchContext(
  x = 0,
  y = 0,
  entropy = Math.random(),
): DiceLaunchContext {
  const nx = normalizeLaunchCoordinate(x)
  const ny = normalizeLaunchCoordinate(y)
  const unit = Number.isFinite(entropy) ? Math.max(0, Math.min(1, entropy)) : 0
  const qx = Math.round((nx + 1) * 32767)
  const qy = Math.round((ny + 1) * 32767)
  const qe = Math.floor(unit * 0xffffffff) >>> 0
  return { x: nx, y: ny, seed: mixSeed(qe, qx, qy) }
}

export function resolveThrowSeed(launch: DiceLaunchContext | null | undefined): number {
  // A neutral fallback seed still throws forward on every axis for callers
  // that do not supply a launch context (for example direct renderer tests).
  if (!launch) return 19
  const qx = Math.round((normalizeLaunchCoordinate(launch.x) + 1) * 32767)
  const qy = Math.round((normalizeLaunchCoordinate(launch.y) + 1) * 32767)
  return mixSeed(launch.seed, qx, qy)
}

export function quaternionFromEuler(euler: FaceRotation): Quaternion {
  const [x, y, z] = [euler.x / 2, euler.y / 2, euler.z / 2]
  const [a, b, c] = [Math.cos(x), Math.cos(y), Math.cos(z)]
  const [d, e, f] = [Math.sin(x), Math.sin(y), Math.sin(z)]
  return {
    x: d * b * c + a * e * f,
    y: a * e * c - d * b * f,
    z: a * b * f + d * e * c,
    w: a * b * c - d * e * f,
  }
}

export function eulerFromQuaternion(q: Quaternion): FaceRotation {
  const { x, y, z, w } = q
  const m13 = 2 * (x * z + y * w)
  const yAngle = Math.asin(Math.max(-1, Math.min(1, m13)))
  if (Math.abs(m13) < 0.9999999) {
    return {
      x: Math.atan2(2 * (x * w - y * z), 1 - 2 * (x * x + y * y)),
      y: yAngle,
      z: Math.atan2(2 * (z * w - x * y), 1 - 2 * (y * y + z * z)),
    }
  }
  return {
    x: Math.atan2(2 * (y * z + x * w), 1 - 2 * (x * x + z * z)),
    y: yAngle,
    z: 0,
  }
}

export function quaternionMultiply(a: Quaternion, b: Quaternion): Quaternion {
  return {
    x: a.w * b.x + a.x * b.w + a.y * b.z - a.z * b.y,
    y: a.w * b.y - a.x * b.z + a.y * b.w + a.z * b.x,
    z: a.w * b.z + a.x * b.y - a.y * b.x + a.z * b.w,
    w: a.w * b.w - a.x * b.x - a.y * b.y - a.z * b.z,
  }
}

export function quaternionConjugate(q: Quaternion): Quaternion {
  return { x: -q.x, y: -q.y, z: -q.z, w: q.w }
}

export function quaternionNormalize(q: Quaternion): Quaternion {
  const length = Math.hypot(q.x, q.y, q.z, q.w)
  if (length < 1e-12) return { x: 0, y: 0, z: 0, w: 1 }
  return { x: q.x / length, y: q.y / length, z: q.z / length, w: q.w / length }
}

export function quaternionExp(r: RotationVector): Quaternion {
  const angle = Math.hypot(r.x, r.y, r.z)
  if (angle < 1e-8) {
    return quaternionNormalize({ x: r.x * 0.5, y: r.y * 0.5, z: r.z * 0.5, w: 1 })
  }
  const half = angle / 2
  const scale = Math.sin(half) / angle
  return { x: r.x * scale, y: r.y * scale, z: r.z * scale, w: Math.cos(half) }
}

export function quaternionLog(input: Quaternion): RotationVector {
  let q = quaternionNormalize(input)
  if (q.w < 0) q = { x: -q.x, y: -q.y, z: -q.z, w: -q.w }
  const length = Math.hypot(q.x, q.y, q.z)
  if (length < 1e-8) return { x: q.x * 2, y: q.y * 2, z: q.z * 2 }
  const angle = 2 * Math.atan2(length, q.w)
  const scale = angle / length
  return { x: q.x * scale, y: q.y * scale, z: q.z * scale }
}

export function quaternionAngleBetween(a: Quaternion, b: Quaternion): number {
  const dot = Math.abs(a.x * b.x + a.y * b.y + a.z * b.z + a.w * b.w)
  return 2 * Math.acos(Math.min(1, dot))
}

function smoothRampIntegral(time: number, accel: number): number {
  if (time <= 0) return 0
  if (time >= accel) return time - accel * 0.5
  const u = time / accel
  return accel * (u * u * u - 0.5 * u * u * u * u)
}

function seededDirection(seed: number, salt: number): RotationVector {
  const azimuth = throwUnit(seed, salt) * Math.PI * 2
  const cosPolar = -1 + 2 * throwUnit(seed, salt + 1)
  const sinPolar = Math.sqrt(Math.max(0, 1 - cosPolar * cosPolar))
  return {
    x: sinPolar * Math.cos(azimuth),
    y: cosPolar,
    z: sinPolar * Math.sin(azimuth),
  }
}

function seededCruiseVelocity(sides: number, seed: number): RotationVector {
  if (sides === 2) {
    return { x: 0.009 + 0.004 * throwUnit(seed, 11), y: 0, z: 0 }
  }
  const magnitude = 0.008 + 0.005 * throwUnit(seed, 11)
  const direction = seededDirection(seed, 12)
  return {
    x: magnitude * direction.x,
    y: magnitude * direction.y,
    z: magnitude * direction.z,
  }
}

export function getThrowInitialVelocity(
  sides: number,
  launch: DiceLaunchContext | null | undefined,
): RotationVector {
  const seed = resolveThrowSeed(launch)
  if (sides === 2) {
    return { x: 0.0045 + 0.0025 * throwUnit(seed, 15), y: 0, z: 0 }
  }
  const magnitude = 0.004 + 0.003 * throwUnit(seed, 15)
  const direction = seededDirection(seed, 12)
  return {
    x: magnitude * direction.x,
    y: magnitude * direction.y,
    z: magnitude * direction.z,
  }
}

function wobbleVector(time: number, sides: number, seed: number): RotationVector {
  const terms = sides === 2
    ? [{
        amp: 0.06 + 0.08 * throwUnit(seed, 20),
        omega: 0.0008 + 0.0011 * throwUnit(seed, 30),
        phase: throwUnit(seed, 40) * Math.PI * 2,
        dir: { x: 1, y: 0, z: 0 },
      }]
    : [0, 1].map((index) => ({
        amp: 0.06 + 0.10 * throwUnit(seed, 20 + index),
        omega: 0.0008 + 0.0014 * throwUnit(seed, 30 + index),
        phase: throwUnit(seed, 40 + index) * Math.PI * 2,
        dir: seededDirection(seed, 50 + index * 2),
      }))
  const sum = { x: 0, y: 0, z: 0 }
  for (const term of terms) {
    const wave = (1 - Math.cos(term.omega * time))
      * Math.sin(term.phase + 0.5 * term.omega * time)
    const scale = term.amp * wave
    sum.x += scale * term.dir.x
    sum.y += scale * term.dir.y
    sum.z += scale * term.dir.z
  }
  return sum
}

export function getThrowTumbleRotationVector(
  elapsedMs: number,
  sides: number,
  launch: DiceLaunchContext | null | undefined,
  initialVelocity?: RotationVector,
): RotationVector {
  // After the budget the tumble coasts to rest instead of spinning on (#7413).
  const time = pendingMotionClock(elapsedMs)
  const seed = resolveThrowSeed(launch)
  const startVelocity = initialVelocity ?? getThrowInitialVelocity(sides, launch)
  const cruise = seededCruiseVelocity(sides, seed)
  const ramp = smoothRampIntegral(time, THROW_ACCEL_MS)
  const wobble = wobbleVector(time, sides, seed)
  return {
    x: startVelocity.x * time + (cruise.x - startVelocity.x) * ramp + wobble.x,
    y: startVelocity.y * time + (cruise.y - startVelocity.y) * ramp + wobble.y,
    z: startVelocity.z * time + (cruise.z - startVelocity.z) * ramp + wobble.z,
  }
}

function isQuaternion(value: FaceRotation | Quaternion): value is Quaternion {
  return 'w' in value
}

export function getThrowTumbleQuaternion(
  elapsedMs: number,
  sides: number,
  base: FaceRotation | Quaternion,
  launch: DiceLaunchContext | null | undefined,
  initialVelocity?: RotationVector,
): Quaternion {
  const rotation = getThrowTumbleRotationVector(elapsedMs, sides, launch, initialVelocity)
  const baseQuaternion = isQuaternion(base) ? base : quaternionFromEuler(base)
  return quaternionMultiply(quaternionExp(rotation), baseQuaternion)
}

export function getThrowTumbleRotation(
  elapsedMs: number,
  sides: number,
  base: FaceRotation | Quaternion,
  launch: DiceLaunchContext | null | undefined,
  initialVelocity?: RotationVector,
): FaceRotation {
  return eulerFromQuaternion(getThrowTumbleQuaternion(elapsedMs, sides, base, launch, initialVelocity))
}

export function getThrowTumbleAngularVelocity(
  elapsedMs: number,
  sides: number,
  base: FaceRotation | Quaternion,
  launch: DiceLaunchContext | null | undefined,
  initialVelocity?: RotationVector,
): RotationVector {
  const dt = 0.25
  const current = getThrowTumbleQuaternion(elapsedMs, sides, base, launch, initialVelocity)
  const next = getThrowTumbleQuaternion(elapsedMs + dt, sides, base, launch, initialVelocity)
  const delta = quaternionLog(quaternionMultiply(next, quaternionConjugate(current)))
  return { x: delta.x / dt, y: delta.y / dt, z: delta.z / dt }
}

export function getThrowTumbleAngularAcceleration(
  elapsedMs: number,
  sides: number,
  base: FaceRotation | Quaternion,
  launch: DiceLaunchContext | null | undefined,
  initialVelocity?: RotationVector,
): RotationVector {
  const dt = 1
  const current = getThrowTumbleAngularVelocity(elapsedMs, sides, base, launch, initialVelocity)
  const next = getThrowTumbleAngularVelocity(elapsedMs + dt, sides, base, launch, initialVelocity)
  return {
    x: (next.x - current.x) / dt,
    y: (next.y - current.y) / dt,
    z: (next.z - current.z) / dt,
  }
}

function seededTurnAxis(seed: number, sides: number): RotationVector {
  if (sides === 2) return { x: 1, y: 0, z: 0 }
  return seededDirection(seed, 70)
}

/**
 * Minimum signed winding along the landing axis that keeps the Hermite path
 * monotonic in the initial angular velocity direction, including the initial
 * angular acceleration. Derived from the derivative of the quintic basis:
 * h10'=(1-s)^2(1+2s-15s^2), h20'=s(1-s)^2(1-2.5s), h01'=30s^2(1-s)^2.
 */
function landingWindingBound(parallel: number, acceleration: number): number {
  if (Math.abs(parallel) < 1e-12) return acceleration / 20
  const uStar = -1 - acceleration / (2 * parallel)
  if (uStar <= 1) return 0.4 * parallel + acceleration / 20
  const c = parallel / 2 + acceleration / 12
  const b = parallel / 15 + acceleration / 30
  const d = parallel / 30
  return c - b * uStar - d * uStar * uStar
}

export function createThrowLanding(
  start: Quaternion,
  goalEuler: FaceRotation,
  initialVelocity: RotationVector,
  durationMs: number,
  sides: number,
  launch: DiceLaunchContext | null | undefined,
  initialAcceleration: RotationVector = ZERO_VECTOR,
): ThrowLandingPlan {
  const duration = Math.max(1, durationMs)
  const goal = quaternionFromEuler(goalEuler)
  const r0 = quaternionLog(quaternionMultiply(goal, quaternionConjugate(start)))
  const theta = Math.hypot(r0.x, r0.y, r0.z)
  const initialDelta = {
    x: initialVelocity.x * duration,
    y: initialVelocity.y * duration,
    z: initialVelocity.z * duration,
  }
  const initialAccelerationScaled = {
    x: initialAcceleration.x * duration * duration,
    y: initialAcceleration.y * duration * duration,
    z: initialAcceleration.z * duration * duration,
  }
  const seed = resolveThrowSeed(launch)
  let totalRotation: RotationVector
  if (theta < 1e-9) {
    const speed = Math.hypot(initialDelta.x, initialDelta.y, initialDelta.z)
    const axis = speed > 1e-9
      ? { x: initialDelta.x / speed, y: initialDelta.y / speed, z: initialDelta.z / speed }
      : seededTurnAxis(seed, sides)
    let turns = 1
    while (2 * Math.PI * turns < Math.max(2 * Math.PI, speed / 2) && turns < 8) turns += 1
    const angle = 2 * Math.PI * turns
    totalRotation = { x: axis.x * angle, y: axis.y * angle, z: axis.z * angle }
  } else {
    const axis = { x: r0.x / theta, y: r0.y / theta, z: r0.z / theta }
    const parallel = initialDelta.x * axis.x + initialDelta.y * axis.y + initialDelta.z * axis.z
    const accelParallel = initialAccelerationScaled.x * axis.x
      + initialAccelerationScaled.y * axis.y
      + initialAccelerationScaled.z * axis.z
    const bound = landingWindingBound(parallel, accelParallel)
    let angle: number
    if (parallel > 1e-9 || (Math.abs(parallel) <= 1e-9 && accelParallel > 1e-9)) {
      // Continue forward in the current angular-velocity direction; add whole
      // turns only as needed to keep the landing monotonic.
      const turns = Math.max(0, Math.ceil((bound - theta) / (2 * Math.PI)))
      angle = theta + 2 * Math.PI * turns
    } else if (parallel < -1e-9 || (Math.abs(parallel) <= 1e-9 && accelParallel < -1e-9)) {
      const turns = Math.max(0, Math.ceil((theta - bound) / (2 * Math.PI)))
      angle = theta - 2 * Math.PI * turns
    } else {
      angle = theta < 0.35 ? theta + 2 * Math.PI : theta
    }
    totalRotation = { x: axis.x * angle, y: axis.y * angle, z: axis.z * angle }
  }
  return {
    start,
    goal,
    goalEuler,
    duration,
    initialDelta,
    initialAcceleration: initialAccelerationScaled,
    totalRotation,
  }
}

/**
 * Choose the landing duration from the launch clock's remaining budget.
 * A response with enough remaining time lands at the 500 ms launch deadline.
 * When the remaining budget is too small (or already spent), finish at the
 * earliest smooth bounded landing instead of restarting a full envelope. If
 * the peak-speed bound cannot be met inside the envelope, keep the shortest
 * attempt found rather than clamping to a full-envelope landing.
 */
export function resolveThrowLandingDuration(
  remainingMs: number,
  start: Quaternion,
  goalEuler: FaceRotation,
  initialVelocity: RotationVector,
  sides: number,
  launch: DiceLaunchContext | null | undefined,
  initialAcceleration: RotationVector = ZERO_VECTOR,
): number {
  const requested = Math.min(SPIN_DURATION_MS, Math.max(0, remainingMs))
  if (requested >= MIN_THROW_LANDING_MS) return requested
  let duration = MIN_THROW_LANDING_MS
  for (let pass = 0; pass < 4; pass++) {
    const plan = createThrowLanding(
      start, goalEuler, initialVelocity, duration, sides, launch, initialAcceleration,
    )
    const total = Math.hypot(plan.totalRotation.x, plan.totalRotation.y, plan.totalRotation.z)
    const smooth = (total * THROW_HERMITE_PEAK) / THROW_LANDING_PEAK_SPEED
    const next = Math.max(MIN_THROW_LANDING_MS, requested, smooth)
    // The envelope is a ceiling, never a target: once the bound needs more than
    // the full envelope, stop at the shortest attempt instead of returning a
    // full 500 ms restart that bypasses the peak-speed bound.
    if (next >= SPIN_DURATION_MS) return duration
    if (next <= duration + 0.5) return next
    duration = next
  }
  return duration
}

export function sampleThrowLandingQuaternion(
  plan: ThrowLandingPlan,
  elapsedMs: number,
): Quaternion {
  const progress = Math.max(0, Math.min(1, elapsedMs / plan.duration))
  if (progress >= 1) return plan.goal
  const s2 = progress * progress
  const s3 = s2 * progress
  const s4 = s3 * progress
  const s5 = s4 * progress
  const h10 = progress - 6 * s3 + 8 * s4 - 3 * s5
  const h20 = 0.5 * s2 - 1.5 * s3 + 1.5 * s4 - 0.5 * s5
  const h01 = 10 * s3 - 15 * s4 + 6 * s5
  const rotation = {
    x: plan.initialDelta.x * h10 + plan.initialAcceleration.x * h20 + plan.totalRotation.x * h01,
    y: plan.initialDelta.y * h10 + plan.initialAcceleration.y * h20 + plan.totalRotation.y * h01,
    z: plan.initialDelta.z * h10 + plan.initialAcceleration.z * h20 + plan.totalRotation.z * h01,
  }
  return quaternionMultiply(quaternionExp(rotation), plan.start)
}

export function getThrowLandingRotation(
  plan: ThrowLandingPlan,
  elapsedMs: number,
): FaceRotation {
  return eulerFromQuaternion(sampleThrowLandingQuaternion(plan, elapsedMs))
}
