import type { DiceFaceArt, DiceLaunchContext, DiceSpinCommand } from './diceTypes'
import { isFunction, isWindowDefined } from '../utils/runtimeChecks'
import { getFaceRotation, type FaceRotation } from './diceProjection'
import { getArtFaceRotation, type FaceFrame } from './diceArtProjection'

export type DiceMotionPhase = 'idle' | 'tumble' | 'spin' | 'target' | 'settled'

export interface ActiveSpin {
  token: number
  face: number
  startedAt: number | null
  from: FaceRotation
  identity: Pick<DiceSpinCommand, 'issueId' | 'threadId' | 'identityLabel'>
}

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
  totalRotation: RotationVector
}

const ZERO_VECTOR: RotationVector = { x: 0, y: 0, z: 0 }
const THROW_ACCEL_MS = 260
/** Total throw budget from activation, kept inside the Roll settle timeout. */
export const THROW_TOTAL_BUDGET_MS = 1560
export const THROW_MIN_LANDING_MS = 240

/**
 * B3 motion budget. Timestamps come from the renderer's own clock, never from
 * a selection timer: the authoritative offer is already committed when a spin
 * begins. The envelope is short enough to stay responsive, but long enough to
 * show acceleration, actual comic faces and a natural deceleration.
 */
export const SPIN_DURATION_MS = 1080

/**
 * Idle face tour (#6964/#7233). Continuous, clock-driven rigid rotation with
 * gently varying axis/speed. No upright face targets, dwell, fixed repeating
 * tour, per-frame randomness or jumps. The seed makes motion reproducible while
 * distinct seeds produce distinct paths. All occupied faces are exposed over
 * time; the d2 flips continuously.
 */
export const IDLE_TOUR_HALF_PERIOD_MS = 12000
export const IDLE_TOUR_TURNS = 4
const IDLE_TOUR_POLE_MARGIN = Math.PI / 12
export const IDLE_COIN_FLIP_RADIANS_PER_MS = Math.PI / 1600

type Matrix3 = readonly [number, number, number, number, number, number, number, number, number]

function multiply(a: Matrix3, b: Matrix3): Matrix3 {
  const cell = (row: number, column: number) =>
    a[row * 3] * b[column] + a[row * 3 + 1] * b[3 + column] + a[row * 3 + 2] * b[6 + column]
  return [cell(0, 0), cell(0, 1), cell(0, 2), cell(1, 0), cell(1, 1), cell(1, 2), cell(2, 0), cell(2, 1), cell(2, 2)]
}

const aboutX = (angle: number): Matrix3 => {
  const c = Math.cos(angle), s = Math.sin(angle)
  return [1, 0, 0, 0, c, -s, 0, s, c]
}

const aboutY = (angle: number): Matrix3 => {
  const c = Math.cos(angle), s = Math.sin(angle)
  return [c, 0, s, 0, 1, 0, -s, 0, c]
}

const aboutZ = (angle: number): Matrix3 => {
  const c = Math.cos(angle), s = Math.sin(angle)
  return [c, -s, 0, s, c, 0, 0, 0, 1]
}

/** Row-major matrix for Three.js's default XYZ Euler order. */
function fromEuler({ x, y, z }: FaceRotation): Matrix3 {
  const a = Math.cos(x), b = Math.sin(x), c = Math.cos(y), d = Math.sin(y), e = Math.cos(z), f = Math.sin(z)
  return [c * e, -c * f, d, a * f + b * e * d, a * e - b * f * d, -b * c, b * f - a * e * d, b * e + a * f * d, a * c]
}

/** Inverse of fromEuler, matching Three.js's XYZ extraction. */
function toEuler(m: Matrix3): FaceRotation {
  const y = Math.asin(Math.max(-1, Math.min(1, m[2])))
  if (Math.abs(m[2]) < 0.9999999) return { x: Math.atan2(-m[5], m[8]), y, z: Math.atan2(-m[1], m[0]) }
  return { x: Math.atan2(m[7], m[4]), y, z: 0 }
}

/** Polar angle of the tour's view direction; it never quite reaches a pole, so motion stays smooth. */
function tourPolar(elapsed: number): number {
  return Math.PI / 2 - (Math.PI / 2 - IDLE_TOUR_POLE_MARGIN) * Math.cos((Math.PI * elapsed) / IDLE_TOUR_HALF_PERIOD_MS)
}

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

function resolveLaunchSeed(launch: DiceLaunchContext | number | null | undefined): number {
  if (typeof launch === 'number') return launch >>> 0
  if (!launch) return 0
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

function smoothRampIntegral(time: number, accel: number): number {
  if (time <= 0) return 0
  if (time >= accel) return time - accel * 0.5
  const u = time / accel
  return accel * (u * u * u - 0.5 * u * u * u * u)
}

function seededCruiseVelocity(sides: number, seed: number): RotationVector {
  if (sides === 2) {
    return { x: 0.0065 + 0.0045 * throwUnit(seed, 11), y: 0, z: 0 }
  }
  const magnitude = 0.007 + 0.005 * throwUnit(seed, 11)
  const azimuth = throwUnit(seed, 12) * Math.PI * 2
  const cosPolar = -1 + 2 * throwUnit(seed, 13)
  const sinPolar = Math.sqrt(Math.max(0, 1 - cosPolar * cosPolar))
  return {
    x: magnitude * sinPolar * Math.cos(azimuth),
    y: magnitude * cosPolar,
    z: magnitude * sinPolar * Math.sin(azimuth),
  }
}

function seededWobble(sides: number, seed: number): RotationVector {
  const terms = sides === 2
    ? [{ amp: 0.0012, omega: 0.0011, phase: throwUnit(seed, 40), dir: { x: 1, y: 0, z: 0 } }]
    : [0, 1].map((index) => {
      const amp = 0.001 + 0.0012 * throwUnit(seed, 20 + index)
      const omega = 0.0008 + 0.0016 * throwUnit(seed, 30 + index)
      const phase = throwUnit(seed, 40 + index) * Math.PI * 2
      const azimuth = throwUnit(seed, 50 + index) * Math.PI * 2
      const cosPolar = -1 + 2 * throwUnit(seed, 60 + index)
      const sinPolar = Math.sqrt(Math.max(0, 1 - cosPolar * cosPolar))
      return {
        amp,
        omega,
        phase,
        dir: { x: sinPolar * Math.cos(azimuth), y: cosPolar, z: sinPolar * Math.sin(azimuth) },
      }
    })
  return terms.reduce<RotationVector>((sum, term) => sum, ZERO_VECTOR)
}

function seededTurnAxis(seed: number, sides: number): RotationVector {
  if (sides === 2) return { x: 1, y: 0, z: 0 }
  const azimuth = throwUnit(seed, 70) * Math.PI * 2
  const cosPolar = -1 + 2 * throwUnit(seed, 71)
  const sinPolar = Math.sqrt(Math.max(0, 1 - cosPolar * cosPolar))
  return { x: sinPolar * Math.cos(azimuth), y: cosPolar, z: sinPolar * Math.sin(azimuth) }
}

function wobbleVector(time: number, sides: number, seed: number): RotationVector {
  const terms = sides === 2
    ? [{ amp: 0.0012, omega: 0.0011, phase: throwUnit(seed, 40) * Math.PI * 2, dir: { x: 1, y: 0, z: 0 } }]
    : [0, 1].map((index) => {
      const amp = 0.001 + 0.0012 * throwUnit(seed, 20 + index)
      const omega = 0.0008 + 0.0016 * throwUnit(seed, 30 + index)
      const phase = throwUnit(seed, 40 + index) * Math.PI * 2
      const azimuth = throwUnit(seed, 50 + index) * Math.PI * 2
      const cosPolar = -1 + 2 * throwUnit(seed, 60 + index)
      const sinPolar = Math.sqrt(Math.max(0, 1 - cosPolar * cosPolar))
      return {
        amp,
        omega,
        phase,
        dir: { x: sinPolar * Math.cos(azimuth), y: cosPolar, z: sinPolar * Math.sin(azimuth) },
      }
    })
  const sum = { x: 0, y: 0, z: 0 }
  for (const term of terms) {
    const wave = (
      Math.sin(term.omega * time + term.phase)
      - Math.sin(term.phase)
      - term.omega * time * Math.cos(term.phase)
    ) / term.omega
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
  launch: DiceLaunchContext | number | null | undefined,
  initialVelocity: RotationVector = ZERO_VECTOR,
): RotationVector {
  const time = Math.max(0, elapsedMs)
  const seed = resolveLaunchSeed(launch)
  const cruise = seededCruiseVelocity(sides, seed)
  const ramp = smoothRampIntegral(time, THROW_ACCEL_MS)
  const wobble = wobbleVector(time, sides, seed)
  return {
    x: initialVelocity.x * time + (cruise.x - initialVelocity.x) * ramp + wobble.x,
    y: initialVelocity.y * time + (cruise.y - initialVelocity.y) * ramp + wobble.y,
    z: initialVelocity.z * time + (cruise.z - initialVelocity.z) * ramp + wobble.z,
  }
}

export function getThrowTumbleQuaternion(
  elapsedMs: number,
  sides: number,
  base: FaceRotation,
  launch: DiceLaunchContext | number | null | undefined,
  initialVelocity: RotationVector = ZERO_VECTOR,
): Quaternion {
  const rotation = getThrowTumbleRotationVector(elapsedMs, sides, launch, initialVelocity)
  return quaternionMultiply(quaternionExp(rotation), quaternionFromEuler(base))
}

export function getThrowTumbleRotation(
  elapsedMs: number,
  sides: number,
  base: FaceRotation,
  launch: DiceLaunchContext | number | null | undefined,
  initialVelocity: RotationVector = ZERO_VECTOR,
): FaceRotation {
  return eulerFromQuaternion(getThrowTumbleQuaternion(elapsedMs, sides, base, launch, initialVelocity))
}

/** Backward-compatible alias for deterministic throw-path tests. */
export function getThrowRotation(
  elapsedMs: number,
  sides: number,
  base: FaceRotation,
  launch: DiceLaunchContext | number | null | undefined,
  initialVelocity: RotationVector = ZERO_VECTOR,
): FaceRotation {
  return getThrowTumbleRotation(elapsedMs, sides, base, launch, initialVelocity)
}

export function getThrowTumbleAngularVelocity(
  elapsedMs: number,
  sides: number,
  base: FaceRotation,
  launch: DiceLaunchContext | number | null | undefined,
  initialVelocity: RotationVector = ZERO_VECTOR,
): RotationVector {
  const dt = 0.25
  const current = getThrowTumbleQuaternion(elapsedMs, sides, base, launch, initialVelocity)
  const next = getThrowTumbleQuaternion(elapsedMs + dt, sides, base, launch, initialVelocity)
  const delta = quaternionLog(quaternionMultiply(next, quaternionConjugate(current)))
  return { x: delta.x / dt, y: delta.y / dt, z: delta.z / dt }
}

export function createThrowLanding(
  start: Quaternion,
  goalEuler: FaceRotation,
  initialVelocity: RotationVector,
  durationMs: number,
  sides: number,
  launch: DiceLaunchContext | number | null | undefined,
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
  const seed = resolveLaunchSeed(launch)
  let totalRotation: RotationVector
  if (theta < 1e-9) {
    const speed = Math.hypot(initialDelta.x, initialDelta.y, initialDelta.z)
    const axis = speed > 1e-9
      ? { x: initialDelta.x / speed, y: initialDelta.y / speed, z: initialDelta.z / speed }
      : seededTurnAxis(seed, sides)
    let turns = 1
    while (2 * Math.PI * turns < Math.max(2 * Math.PI, speed / 2)) turns += 1
    const angle = 2 * Math.PI * turns
    totalRotation = { x: axis.x * angle, y: axis.y * angle, z: axis.z * angle }
  } else {
    const axis = { x: r0.x / theta, y: r0.y / theta, z: r0.z / theta }
    const parallel = initialDelta.x * axis.x + initialDelta.y * axis.y + initialDelta.z * axis.z
    let angle: number
    if (parallel > 1e-9) {
      angle = theta
      while (angle < parallel / 2) angle += 2 * Math.PI
    } else if (parallel < -1e-9) {
      angle = theta - 2 * Math.PI
      while (Math.abs(angle) < Math.abs(parallel) / 2) angle -= 2 * Math.PI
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
    totalRotation,
  }
}

export function sampleThrowLandingQuaternion(
  plan: ThrowLandingPlan,
  elapsedMs: number,
): Quaternion {
  const progress = Math.max(0, Math.min(1, elapsedMs / plan.duration))
  if (progress >= 1) return plan.goal
  const h10 = progress * (1 - progress) * (1 - progress)
  const h01 = progress * progress * (3 - 2 * progress)
  const rotation = {
    x: plan.initialDelta.x * h10 + plan.totalRotation.x * h01,
    y: plan.initialDelta.y * h10 + plan.totalRotation.y * h01,
    z: plan.initialDelta.z * h10 + plan.totalRotation.z * h01,
  }
  return quaternionMultiply(quaternionExp(rotation), plan.start)
}

export function getThrowLandingRotation(
  plan: ThrowLandingPlan,
  elapsedMs: number,
): FaceRotation {
  return eulerFromQuaternion(sampleThrowLandingQuaternion(plan, elapsedMs))
}

/** Stable numeric seed from a string (face-art identity) so remounts are reproducible. */
export function hashIdleSeed(value: string): number {
  let hash = 2166136261
  for (let i = 0; i < value.length; i++) {
    hash ^= value.charCodeAt(i)
    hash = Math.imul(hash, 16777619)
  }
  return hash >>> 0
}

/**
 * Clock-driven idle pose `elapsed` ms after idle motion started from `base`.
 * It equals `base` at 0. The path is a smooth, seeded modulation of a full-
 * coverage sphere tour: varying axis/speed, no upright targets, no dwell, no
 * fixed repeating tour, and no per-frame randomness. A d2 flips continuously.
 */
export function getIdleRotation(elapsed: number, sides: number, base: FaceRotation, seed = 0): FaceRotation {
  const time = Math.max(0, elapsed)
  if (sides === 2) {
    const speed = IDLE_COIN_FLIP_RADIANS_PER_MS * (0.82 + 0.36 * seedUnit(seed, 1))
    const wobble = 0.18 * Math.sin(time * 0.00043 + seedUnit(seed, 2) * Math.PI * 2)
      + 0.08 * Math.sin(time * 0.0011 + seedUnit(seed, 3) * Math.PI * 2)
    return { x: base.x + time * speed * (1 + wobble), y: base.y, z: base.z }
  }
  // Phase/rate offsets derived from the seed vary the path without breaking
  // full-sphere coverage: the base tour still sweeps pole-to-pole while the
  // seeded wobble slowly reorients that sweep. Every perturbation is zero at
  // t=0 so the pose starts exactly at `base` (no snap on pause/resume/switch).
  const phase = seedUnit(seed, 4) * Math.PI * 2
  const phase2 = seedUnit(seed, 5) * Math.PI * 2
  const rateA = 0.00021 + 0.00008 * seedUnit(seed, 6)
  const rateB = 0.00013 + 0.00006 * seedUnit(seed, 7)
  const azimuth = (2 * Math.PI * IDLE_TOUR_TURNS * time) / IDLE_TOUR_HALF_PERIOD_MS
    + 0.22 * (Math.sin(time * rateA + phase) - Math.sin(phase))
  const polar = Math.PI / 2 - (Math.PI / 2 - IDLE_TOUR_POLE_MARGIN)
    * Math.cos((Math.PI * time) / IDLE_TOUR_HALF_PERIOD_MS + 0.18 * (Math.sin(time * rateB + phase2) - Math.sin(phase2)))
  const wobble = multiply(
    multiply(
      aboutY(0.14 * (Math.sin(time * 0.00017 + phase) - Math.sin(phase))),
      aboutX(0.12 * (Math.sin(time * 0.00029 + phase2) - Math.sin(phase2))),
    ),
    aboutZ(0.10 * (Math.sin(time * 0.00023 + phase + 0.7) - Math.sin(phase + 0.7))),
  )
  const frame = multiply(aboutY(-polar), aboutZ(-azimuth))
  return toEuler(multiply(multiply(multiply(wobble, frame), aboutY(tourPolar(0))), fromEuler(base)))
}

/** Backward-compatible alias; prefer getIdleRotation. */
export function getIdleTourRotation(elapsed: number, sides: number, base: FaceRotation): FaceRotation {
  return getIdleRotation(elapsed, sides, base, 0)
}

/** Pick the Euler representation equivalent to `next` that is closest to `prev` (avoids gimbal jumps). */
export function unwrapEulerNear(next: FaceRotation, prev: FaceRotation): FaceRotation {
  const candidates: FaceRotation[] = [
    next,
    { x: next.x + Math.PI, y: Math.PI - next.y, z: next.z + Math.PI },
    { x: next.x - Math.PI, y: -Math.PI - next.y, z: next.z - Math.PI },
  ]
  let best = next
  let bestDist = Infinity
  for (const candidate of candidates) {
    const x = candidate.x + Math.round((prev.x - candidate.x) / (2 * Math.PI)) * 2 * Math.PI
    const y = candidate.y + Math.round((prev.y - candidate.y) / (2 * Math.PI)) * 2 * Math.PI
    const z = candidate.z + Math.round((prev.z - candidate.z) / (2 * Math.PI)) * 2 * Math.PI
    const dist = Math.hypot(x - prev.x, y - prev.y, z - prev.z)
    if (dist < bestDist) {
      bestDist = dist
      best = { x, y, z }
    }
  }
  return best
}

export function easeInOutCubic(t: number): number {
  return t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2
}

export function prefersReducedMotionFallback(): boolean {
  return (
    isWindowDefined() &&
    isFunction(window.matchMedia) &&
    window.matchMedia('(prefers-reduced-motion: reduce)').matches
  )
}

/** Target rotation for a face, with d2's binary coin landing kept explicit. */
export function getSettledFaceRotation(
  face: number,
  sides: number,
  normals: Parameters<typeof getFaceRotation>[1],
  frames?: ReadonlyMap<number, FaceFrame>,
): FaceRotation {
  if (sides === 2) return { x: face === 2 ? Math.PI : 0, y: 0, z: 0 }
  const frame = sides <= 20 ? frames?.get(face) : undefined
  return frame ? getArtFaceRotation(frame) : getFaceRotation(face, normals)
}

/**
 * Content identity for the comic face projections. Callers legitimately build
 * a fresh array on every render; the GPU atlas must be rebuilt only when an
 * issue/thread/cover tuple actually changes, not when the array reference does.
 * Typed action faces participate too: a changed action kind or target is a new
 * atlas.
 */
export function serializeDiceFaceArt(faceArt: readonly DiceFaceArt[] | null | undefined): string {
  if (faceArt == null) return 'none'
  return JSON.stringify(faceArt.map((entry) => {
    const action = entry.action
    const target = action && action.kind !== 'roll-again' ? action.target : null
    return [
      entry.face,
      entry.issueId,
      entry.threadId ?? null,
      entry.coverUrl,
      entry.identityLabel ?? null,
      action
        ? [
            action.kind,
            target?.issueId ?? null,
            target?.threadId ?? null,
            target?.identityLabel ?? null,
            target?.reason ?? null,
          ]
        : null,
    ]
  }))
}
