import type { DiceFaceArt, DiceSpinCommand } from './diceTypes'
import { isFunction, isWindowDefined } from '../utils/runtimeChecks'
import { getFaceRotation, type FaceRotation } from './diceProjection'
import { getArtFaceRotation, type FaceFrame } from './diceArtProjection'

export type DiceMotionPhase = 'idle' | 'tumble' | 'throw' | 'spin' | 'target' | 'settled'

export interface ActiveSpin {
  token: number
  face: number
  startedAt: number | null
  from: FaceRotation
  identity: Pick<DiceSpinCommand, 'issueId' | 'threadId' | 'identityLabel'>
}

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

/**
 * Launch state for a continuous throw: the axis-angle angular velocity and the
 * clock when the throw started. The seed determines the initial axis/speed
 * so the same click + entropy always reproduces the path.
 */
export interface ThrowLaunch {
  /** Axis-angle angular velocity (radians per ms). Magnitude is speed; direction is axis. */
  angularVelocity: { x: number; y: number; z: number }
  /** Timestamp when the throw started (from the renderer's clock). */
  startedAt: number
  /** The seed used to generate this launch; kept for reproducibility. */
  seed: number
}

/**
 * Deterministic seed -> unit values used to shape the initial angular velocity.
 * The seed combines pointer coordinates (when available) with fresh entropy.
 */
function launchSeedUnit(seed: number, salt: number): number {
  const x = Math.sin(seed * 127.1 + salt * 311.7) * 43758.5453123
  return x - Math.floor(x)
}

/**
 * Create a throw launch state from a seed. The seed mixes pointer position
 * (normalized 0..1) with fresh entropy so repeat clicks at the same position
 * still vary the trajectory. Keyboard/assistive activation uses a neutral seed
 * (0.5, 0.5) plus entropy.
 */
export function createThrowLaunch(
  seed: number,
  startedAt: number,
): ThrowLaunch {
  // Base speed range: 0.008 to 0.018 rad/ms (tuned for SPIN_DURATION_MS ~1080ms)
  const baseSpeed = 0.008 + 0.01 * launchSeedUnit(seed, 1)
  // Axis: sample a random point on the unit sphere, biased away from pure X/Y/Z
  // so the die doesn't just tumble on one axis.
  const u = launchSeedUnit(seed, 2)
  const v = launchSeedUnit(seed, 3)
  const theta = 2 * Math.PI * u
  const phi = Math.acos(2 * v - 1)
  const axisX = Math.sin(phi) * Math.cos(theta)
  const axisY = Math.sin(phi) * Math.sin(theta)
  const axisZ = Math.cos(phi)
  // Add a slight wobble component so motion isn't perfectly rigid
  const wobbleAmp = 0.15 * launchSeedUnit(seed, 4)
  return {
    angularVelocity: {
      x: axisX * baseSpeed * (1 + wobbleAmp),
      y: axisY * baseSpeed * (1 + wobbleAmp),
      z: axisZ * baseSpeed * (1 + wobbleAmp),
    },
    startedAt,
    seed,
  }
}

/**
 * Quaternion representing an axis-angle rotation.
 */
interface AxisAngle {
  x: number
  y: number
  z: number
  angle: number
}

interface Quat {
  x: number
  y: number
  z: number
  w: number
}

/**
 * Convert axis-angle to quaternion.
 */
function axisAngleToQuat(aa: AxisAngle): Quat {
  const half = aa.angle * 0.5
  const s = Math.sin(half)
  return {
    x: aa.x * s,
    y: aa.y * s,
    z: aa.z * s,
    w: Math.cos(half),
  }
}

/**
 * Multiply two quaternions (q1 * q2).
 */
function quatMultiply(q1: Quat, q2: Quat): Quat {
  return {
    x: q1.w * q2.x + q1.x * q2.w + q1.y * q2.z - q1.z * q2.y,
    y: q1.w * q2.y - q1.x * q2.z + q1.y * q2.w + q1.z * q2.x,
    z: q1.w * q2.z + q1.x * q2.y - q1.y * q2.x + q1.z * q2.w,
    w: q1.w * q2.w - q1.x * q2.x - q1.y * q2.y - q1.z * q2.z,
  }
}

/**
 * Slerp between two quaternions.
 */
function quatSlerp(q1: Quat, q2: Quat, t: number): Quat {
  let dot = q1.x * q2.x + q1.y * q2.y + q1.z * q2.z + q1.w * q2.w
  const q2Adj = dot < 0 ? { x: -q2.x, y: -q2.y, z: -q2.z, w: -q2.w } : q2
  dot = Math.abs(dot)
  if (dot > 0.999999) {
    return {
      x: q1.x + t * (q2Adj.x - q1.x),
      y: q1.y + t * (q2Adj.y - q1.y),
      z: q1.z + t * (q2Adj.z - q1.z),
      w: q1.w + t * (q2Adj.w - q1.w),
    }
  }
  const theta = Math.acos(Math.min(1, Math.max(-1, dot)))
  const sinTheta = Math.sin(theta)
  const s1 = Math.sin((1 - t) * theta) / sinTheta
  const s2 = Math.sin(t * theta) / sinTheta
  return {
    x: q1.x * s1 + q2Adj.x * s2,
    y: q1.y * s1 + q2Adj.y * s2,
    z: q1.z * s1 + q2Adj.z * s2,
    w: q1.w * s1 + q2Adj.w * s2,
  }
}

/**
 * Convert quaternion to Euler angles (XYZ order, matching Three.js).
 */
function quatToEuler(q: Quat): FaceRotation {
  const m13 = 2 * (q.x * q.z + q.y * q.w)
  const y = Math.asin(Math.min(1, Math.max(-1, m13)))
  if (Math.abs(m13) < 0.9999999) {
    return {
      x: Math.atan2(2 * (q.x * q.w - q.y * q.z), 1 - 2 * (q.x * q.x + q.y * q.y)),
      y,
      z: Math.atan2(2 * (q.z * q.w - q.x * q.y), 1 - 2 * (q.y * q.y + q.z * q.z)),
    }
  }
  return {
    x: Math.atan2(2 * (q.y * q.z + q.x * q.w), 1 - 2 * (q.x * q.x + q.z * q.z)),
    y,
    z: 0,
  }
}

/**
 * Convert Euler to quaternion.
 */
function eulerToQuat(e: FaceRotation): Quat {
  const x = e.x * 0.5
  const y = e.y * 0.5
  const z = e.z * 0.5
  const cx = Math.cos(x)
  const sx = Math.sin(x)
  const cy = Math.cos(y)
  const sy = Math.sin(y)
  const cz = Math.cos(z)
  const sz = Math.sin(z)
  return {
    x: sx * cy * cz - cx * sy * sz,
    y: cx * sy * cz + sx * cy * sz,
    z: cx * cy * sz - sx * sy * cz,
    w: cx * cy * cz + sx * sy * sz,
  }
}

/**
 * Compute the continuous throw rotation at a given elapsed time.
 *
 * The throw follows a natural physical arc: initial angular velocity decays
 * exponentially while steering toward the target face. The steering is a
 * quaternion slerp that increases in influence as the throw progresses, so
 * the die continuously moves from its current pose toward the settled face
 * without a hard handoff or backwards correction.
 *
 * A d2 takes the dedicated upright coin-flip path (a quaternion path cannot
 * express a multi-turn flip); every other solid uses the free-flight/steering
 * blend below.
 *
 * @param elapsed - Milliseconds since the throw started
 * @param launch - The throw launch state (angular velocity, start time, seed)
 * @param startRotation - The die's rotation when the throw started
 * @param targetRotation - The authoritative settled face rotation to steer toward
 * @param sides - Number of die sides (affects d2 handling)
 * @param spinDurationMs - Total duration budget for the throw (default SPIN_DURATION_MS)
 * @returns The current rotation as Euler angles
 */
export function getContinuousThrowRotation(
  elapsed: number,
  launch: ThrowLaunch,
  startRotation: FaceRotation,
  targetRotation: FaceRotation,
  sides: number,
  spinDurationMs: number = SPIN_DURATION_MS,
): FaceRotation {
  const t = Math.min(1, Math.max(0, elapsed / spinDurationMs))

  // The authoritative d2 landing is an upright coin flip: the coin always
  // turns forward (positive X) by at least one full revolution before settling
  // on face 1 (x = 0) or face 2 (x = PI), matching the forced full turns plus
  // forward X flip the landing always had (#7234). The eased profile starts at
  // rest, accelerates through the flip and decelerates to an exact stop; the
  // final pose is upright modulo whole turns, and the renderer snaps to the
  // exact target when the throw completes.
  if (sides === 2) {
    const turn = 2 * Math.PI
    const shortest = targetRotation.x - startRotation.x
    const fullTurns = Math.max(0, Math.ceil((turn - shortest) / turn))
    const delta = shortest + fullTurns * turn
    const eased = easeInOutCubic(t)
    return {
      x: startRotation.x + delta * eased,
      y: startRotation.y + (targetRotation.y - startRotation.y) * eased,
      z: startRotation.z + (targetRotation.z - startRotation.z) * eased,
    }
  }

  // Exponential decay of angular velocity: fast start, natural deceleration
  // Decay factor chosen so velocity is ~3% of initial at t=1
  const decayRate = 5.8

  // Angular displacement from initial velocity (integrated with decay)
  // For constant decay: ∫ v0 * exp(-decay * t) dt = v0/decay * (1 - exp(-decay * t))
  const integratedScale = (1 - Math.exp(-decayRate * t)) / decayRate

  // Initial angular velocity vector (rad/ms)
  const wx = launch.angularVelocity.x
  const wy = launch.angularVelocity.y
  const wz = launch.angularVelocity.z
  const speed = Math.sqrt(wx * wx + wy * wy + wz * wz)

  // Free-flight rotation from initial angular velocity (as a delta from start)
  // Total angle = speed * spinDurationMs * integratedScale
  const freeAngle = speed * spinDurationMs * integratedScale
  const freeAxis: AxisAngle = speed > 0
    ? { x: wx / speed, y: wy / speed, z: wz / speed, angle: freeAngle }
    : { x: 1, y: 0, z: 0, angle: 0 }
  const freeQuat = axisAngleToQuat(freeAxis)

  // Starting orientation as quaternion
  const startQuat = eulerToQuat(startRotation)

  // Free-flight orientation at time t (startQuat * freeQuat)
  const freeOrientation = quatMultiply(startQuat, freeQuat)

  // Target orientation as quaternion
  const targetQuat = eulerToQuat(targetRotation)

  // Steering influence: starts at 0, reaches 1 at t=1 with ease-in-out
  // This creates a smooth transition from free flight to targeted landing
  const steerT = t < 0.5 ? 2 * t * t : 1 - Math.pow(-2 * t + 2, 2) / 2

  // Blend free-flight orientation toward target
  const blendedQuat = quatSlerp(freeOrientation, targetQuat, steerT)

  return quatToEuler(blendedQuat)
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
