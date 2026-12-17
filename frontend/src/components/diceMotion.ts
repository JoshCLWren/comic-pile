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

/* -------------------------------------------------------------------------- */
/* Pointer-seeded continuous throw (#7234)                                    */
/* -------------------------------------------------------------------------- */

/** Fresh entropy for one activation. Reused only for animation, never for the draw. */
export function freshDiceLaunchSeed(): number {
  return Math.floor(Math.random() * 0x100000000)
}

/**
 * Normalize an activation point to the die's own box. A missing point/box (or
 * a keyboard/assistive activation) is neutral; every activation still gets a
 * fresh seed, so two presses at the same spot take different trajectories.
 */
export function createDiceLaunch(
  point: { x: number; y: number } | null,
  rect: { left: number; top: number; width: number; height: number } | null,
  seed = freshDiceLaunchSeed(),
): DiceLaunchContext {
  if (!point || !rect || rect.width <= 0 || rect.height <= 0) return { x: 0, y: 0, seed }
  const unit = (value: number) => Math.max(-1, Math.min(1, value))
  return {
    x: unit(((point.x - rect.left) / rect.width) * 2 - 1),
    y: unit(((point.y - rect.top) / rect.height) * 2 - 1),
    seed,
  }
}

type Quat = readonly [number, number, number, number]
type Vec3 = readonly [number, number, number]

const ROLL_ACCEL_TAU_MS = 170
/** Critically damped steering time constant: fast enough for a late response. */
const ROLL_STEER_TAU_MS = 80
const ROLL_OMEGA_BASE = 0.018
const ROLL_OMEGA_MAX = 0.06
/** A thrown die completes a revolution before it can land, even on its starting face. */
const ROLL_MIN_TRAVEL = 2 * Math.PI * 0.92
const ROLL_SETTLE_EPS = 0.02

function quatFromEuler({ x, y, z }: FaceRotation): Quat {
  const [a, b, c] = [x / 2, y / 2, z / 2]
  const [ca, cb, cc] = [Math.cos(a), Math.cos(b), Math.cos(c)]
  const [sa, sb, sc] = [Math.sin(a), Math.sin(b), Math.sin(c)]
  return [sa * cb * cc + ca * sb * sc, ca * sb * cc - sa * cb * sc, ca * cb * sc + sa * sb * cc, ca * cb * cc - sa * sb * sc]
}

function quatMultiply(p: Quat, q: Quat): Quat {
  return [
    p[3] * q[0] + p[0] * q[3] + p[1] * q[2] - p[2] * q[1],
    p[3] * q[1] - p[0] * q[2] + p[1] * q[3] + p[2] * q[0],
    p[3] * q[2] + p[0] * q[1] - p[1] * q[0] + p[2] * q[3],
    p[3] * q[3] - p[0] * q[0] - p[1] * q[1] - p[2] * q[2],
  ]
}

function quatNormalize(q: Quat): Quat {
  const length = Math.hypot(q[0], q[1], q[2], q[3]) || 1
  return [q[0] / length, q[1] / length, q[2] / length, q[3] / length]
}

/** Rotation-vector step (`|v|` is the angle) in the die's local frame. */
function quatFromVector(v: Vec3): Quat {
  const angle = length3(v)
  if (angle < 1e-12) return [0, 0, 0, 1]
  const scale = Math.sin(angle / 2) / angle
  return [v[0] * scale, v[1] * scale, v[2] * scale, Math.cos(angle / 2)]
}

/** Three.js's XYZ extraction, matching the renderer's Euler order. */
function quatToEuler(q: Quat): FaceRotation {
  const [x, y, z, w] = q
  const m13 = 2 * (x * z + y * w)
  const pitch = Math.asin(Math.max(-1, Math.min(1, m13)))
  if (Math.abs(m13) < 0.9999999) {
    return {
      x: Math.atan2(2 * (x * w - y * z), 1 - 2 * (x * x + y * y)),
      y: pitch,
      z: Math.atan2(2 * (z * w - x * y), 1 - 2 * (y * y + z * z)),
    }
  }
  return { x: Math.atan2(2 * (y * z + x * w), 1 - 2 * (x * x + z * z)), y: pitch, z: 0 }
}

/** Test-only view of the Euler extraction used for renderer poses. */
export function peekQuatToEuler(q: Quat): FaceRotation {
  return quatToEuler(q)
}

/** Shortest rotation vector represented by a quaternion. */
function quatToVector(p: Quat): Vec3 {
  const sign = p[3] < 0 ? -1 : 1
  const v: Vec3 = [p[0] * sign, p[1] * sign, p[2] * sign]
  const length = length3(v)
  if (length < 1e-12) return [0, 0, 0]
  const angle = 2 * Math.atan2(length, Math.max(0, p[3] * sign))
  return scale3(v, angle / length)
}

/** Rotation still needed in the world frame; stationary for a held target. */
function targetVector(q: Quat, target: Quat): Vec3 {
  return quatToVector(quatMultiply(target, [-q[0], -q[1], -q[2], q[3]]))
}

/** Test-only view of the internal steering vector (motion-path assertions). */
export function peekTargetVector(q: Quat, target: Quat): Vec3 {
  return targetVector(q, target)
}

function length3(v: Vec3): number {
  return Math.hypot(v[0], v[1], v[2])
}

function scale3(v: Vec3, factor: number): Vec3 {
  return [v[0] * factor, v[1] * factor, v[2] * factor]
}

function blend3(from: Vec3, to: Vec3, alpha: number): Vec3 {
  return [from[0] + (to[0] - from[0]) * alpha, from[1] + (to[1] - from[1]) * alpha, from[2] + (to[2] - from[2]) * alpha]
}

export interface DiceThrowState {
  launch: DiceLaunchContext
  /** Current rigid pose; the single source of continuity across the whole throw. */
  quaternion: Quat
  /** Current angular velocity in the die's local frame, radians per millisecond. */
  omega: Vec3
  /** The velocity the throw accelerates toward before a target exists. */
  launchOmega: Vec3
  startedAt: number | null
  /** First frame at which an authoritative target was known. */
  targetSince: number | null
  /** Total angular distance travelled, used to keep a full physical revolution. */
  travelled: number
}

export interface DiceThrowFrame {
  state: DiceThrowState
  rotation: FaceRotation
  settled: boolean
}

/** Seed one continuous throw from the presented pose and the activation context. */
export function createDiceThrow(from: FaceRotation, launch: DiceLaunchContext): DiceThrowState {
  const u1 = seedUnit(launch.seed, 11)
  const u2 = seedUnit(launch.seed, 12)
  const u3 = seedUnit(launch.seed, 13)
  const u4 = seedUnit(launch.seed, 14)
  const px = Math.max(-1, Math.min(1, launch.x))
  const py = Math.max(-1, Math.min(1, launch.y))
  // Positive components keep every throw moving forward on all three axes;
  // pointer position and fresh entropy bend the axis and set the launch speed.
  const axis: Vec3 = [0.55 + 0.22 * u1 + 0.28 * px, 0.8 + 0.24 * u2 + 0.34 * py, 0.42 + 0.2 * u3 + 0.14 * px * py]
  const norm = length3(axis) || 1
  const speed = ROLL_OMEGA_BASE * (0.86 + 0.3 * u4)
  const launchOmega = scale3(axis, speed / norm)
  // Start from rest and accelerate into the throw: the first frame is a small
  // continuation of the presented pose, not an instantaneous velocity jump.
  return { launch, quaternion: quatFromEuler(from), omega: [0, 0, 0], launchOmega, startedAt: null, targetSince: null, travelled: 0 }
}

/**
 * Integrate one frame of the same throw. Before the target arrives the die
 * accelerates toward its seeded angular velocity. Once it arrives, a critically
 * damped steering torque turns the existing angular velocity toward the exact
 * upright target: no restart, no reversal, no decorative extra spin. The step
 * is clamped to the remaining angle so it can never overshoot.
 */
export let lastSteerDebug: unknown = null

export function advanceDiceThrow(
  state: DiceThrowState,
  deltaMs: number,
  now: number,
  target: FaceRotation | null,
): DiceThrowFrame {
  const dt = Math.max(0, Math.min(60, deltaMs))
  const startedAt = state.startedAt ?? now
  const quaternion = state.quaternion
  const targetQuat = target == null ? null : quatFromEuler(target)
  const targetSince = targetQuat != null && state.targetSince == null ? now : state.targetSince
  const deadline = Math.max(startedAt + SPIN_DURATION_MS, targetSince == null ? 0 : targetSince + 240)
  const remaining = targetQuat == null ? 0 : length3(targetVector(quaternion, targetQuat))
  const steering = targetQuat != null && state.travelled >= ROLL_MIN_TRAVEL

  if (targetQuat != null && (now >= deadline || (steering && remaining <= ROLL_SETTLE_EPS))) {
    return {
      state: { ...state, startedAt, targetSince, quaternion: targetQuat, omega: [0, 0, 0] },
      // The caller applies this exact Euler pose, preserving upright cover registration.
      rotation: target as FaceRotation,
      settled: true,
    }
  }

  let omega: Vec3
  if (steering && targetQuat != null) {
    const v = targetVector(quaternion, targetQuat)
    lastSteerDebug = { now, steering, v, omegaIn: state.omega, travelled: state.travelled, q: quaternion, tq: targetQuat }
    const stiffness = 1 / (ROLL_STEER_TAU_MS * ROLL_STEER_TAU_MS)
    const damping = 2 / ROLL_STEER_TAU_MS
    omega = [
      state.omega[0] + (v[0] * stiffness - state.omega[0] * damping) * dt,
      state.omega[1] + (v[1] * stiffness - state.omega[1] * damping) * dt,
      state.omega[2] + (v[2] * stiffness - state.omega[2] * damping) * dt,
    ]
    const speed = length3(omega)
    if (speed > ROLL_OMEGA_MAX) omega = scale3(omega, ROLL_OMEGA_MAX / speed)
  } else {
    omega = blend3(state.omega, state.launchOmega, 1 - Math.exp(-dt / ROLL_ACCEL_TAU_MS))
  }

  let step = length3(omega) * dt
  if (steering && remaining > 0 && step > remaining) {
    omega = scale3(omega, remaining / step)
    step = remaining
  }
  // Angular velocity is world-frame, so the step is applied on the left; the
  // target vector seen by the controller stays still as the die rotates.
  const next = quatNormalize(quatMultiply(quatFromVector(scale3(omega, dt)), quaternion))
  return {
    state: { ...state, startedAt, targetSince, quaternion: next, omega, travelled: state.travelled + step },
    rotation: quatToEuler(next),
    settled: false,
  }
}
