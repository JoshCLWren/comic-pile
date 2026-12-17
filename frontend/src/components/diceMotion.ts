import type { DiceFaceArt, DiceSpinCommand } from './diceTypes'
import { isFunction, isWindowDefined } from '../utils/runtimeChecks'
import { getFaceRotation, type FaceRotation } from './diceProjection'
import { getArtFaceRotation, type FaceFrame } from './diceArtProjection'

export type DiceMotionPhase = 'idle' | 'tumble' | 'spin' | 'target' | 'settled'

export interface ActiveSpin {
  token: number
  face: number
  startedAt: number
  identity: Pick<DiceSpinCommand, 'issueId' | 'threadId' | 'identityLabel'>
  /** Continuous throw landing captured when the authoritative target arrived (#7234). */
  landing: ThrowLanding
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

/**
 * Continuous pointer-seeded throw (#7234). Quaternions keep the tumble and the
 * landing on one coherent rotation: the tumble is a closed-form, seeded,
 * accelerating spin from the activation pose, and the landing is a shortest-
 * arc deceleration onto `getSettledFaceRotation` with no extra decorative
 * turn and no backwards correction.
 */
export type Quat = readonly [number, number, number, number]
export interface ThrowAxis {
  x: number
  y: number
  z: number
}

/** Quaternion for Three.js's default XYZ Euler order. */
export function quatFromEuler({ x, y, z }: FaceRotation): Quat {
  const [a, b, c] = [x / 2, y / 2, z / 2]
  const [sx, sy, sz] = [Math.sin(a), Math.sin(b), Math.sin(c)]
  const [cx, cy, cz] = [Math.cos(a), Math.cos(b), Math.cos(c)]
  return [
    sx * cy * cz + cx * sy * sz,
    cx * sy * cz - sx * cy * sz,
    cx * cy * sz + sx * sy * cz,
    cx * cy * cz - sx * sy * sz,
  ]
}

function quatToMatrix([x, y, z, w]: Quat): Matrix3 {
  const [xx, yy, zz] = [x * x, y * y, z * z]
  const [xy, xz, yz] = [x * y, x * z, y * z]
  const [wx, wy, wz] = [w * x, w * y, w * z]
  return [
    1 - 2 * (yy + zz), 2 * (xy - wz), 2 * (xz + wy),
    2 * (xy + wz), 1 - 2 * (xx + zz), 2 * (yz - wx),
    2 * (xz - wy), 2 * (yz + wx), 1 - 2 * (xx + yy),
  ]
}

/** XYZ Euler representation of a quaternion, matching `fromEuler`. */
export function quatToEuler(quat: Quat): FaceRotation {
  return toEuler(quatToMatrix(quat))
}

/** Hamilton product; `quatMul(after, before)` applies `before` first. */
export function quatMul(a: Quat, b: Quat): Quat {
  const [ax, ay, az, aw] = a
  const [bx, by, bz, bw] = b
  return [
    aw * bx + ax * bw + ay * bz - az * by,
    aw * by - ax * bz + ay * bw + az * bx,
    aw * bz + ax * by - ay * bx + az * bw,
    aw * bw - ax * bx - ay * by - az * bz,
  ]
}

/** Unit quaternion for a rotation of `angle` radians about `axis`. */
export function quatAxisAngle(axis: ThrowAxis, angle: number): Quat {
  const length = Math.hypot(axis.x, axis.y, axis.z) || 1
  const half = angle / 2
  const s = Math.sin(half) / length
  return [axis.x * s, axis.y * s, axis.z * s, Math.cos(half)]
}

function quatDot(a: Quat, b: Quat): number {
  return a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3]
}

/** Rotation angle of the shortest arc between two orientations, in [0, PI]. */
export function quatAngleBetween(a: Quat, b: Quat): number {
  return 2 * Math.acos(Math.min(1, Math.abs(quatDot(a, b))))
}

/** Shortest-arc spherical interpolation; exact at t = 0 and t = 1. */
export function quatSlerp(a: Quat, b: Quat, t: number): Quat {
  const dot = quatDot(a, b)
  const target: Quat = dot < 0 ? [-b[0], -b[1], -b[2], -b[3]] : b
  const cosine = Math.abs(dot)
  if (cosine > 0.9995) {
    const lerped: Quat = [
      a[0] + (target[0] - a[0]) * t,
      a[1] + (target[1] - a[1]) * t,
      a[2] + (target[2] - a[2]) * t,
      a[3] + (target[3] - a[3]) * t,
    ]
    const norm = Math.hypot(lerped[0], lerped[1], lerped[2], lerped[3]) || 1
    return [lerped[0] / norm, lerped[1] / norm, lerped[2] / norm, lerped[3] / norm]
  }
  const theta = Math.acos(cosine)
  const sinTheta = Math.sin(theta)
  const s0 = Math.sin((1 - t) * theta) / sinTheta
  const s1 = Math.sin(t * theta) / sinTheta
  return [
    a[0] * s0 + target[0] * s1,
    a[1] * s0 + target[1] * s1,
    a[2] * s0 + target[2] * s1,
    a[3] * s0 + target[3] * s1,
  ]
}

/** Tumble ramp window: the throw accelerates from rest over this long. */
export const THROW_RAMP_MS = 320
/** Legacy tumble magnitude (rad/ms) used as the seeded cruise base (#7234). */
export const THROW_BASE_CRUISE = 0.008
const THROW_DEFAULT_AXIS: ThrowAxis = { x: 4, y: 6, z: 3.5 }

/**
 * Seeded tumble axis (#7234). The d2 keeps its end-over-end flip about x. A
 * seed of 0 (no launch context) keeps one deterministic legacy direction, so
 * non-Roll callers stay reproducible; every seeded axis stays in the same
 * positive octant neighborhood, so distinct pointer positions and entropy
 * reshape the path without ever inverting the tumble.
 */
export function getThrowAxis(seed: number, sides: number): ThrowAxis {
  if (sides === 2) return { x: 1, y: 0, z: 0 }
  if (seed === 0) return THROW_DEFAULT_AXIS
  const wobble = (salt: number) => seedUnit(seed, salt) * 2 - 1
  return {
    x: THROW_DEFAULT_AXIS.x + 2.4 * wobble(11),
    y: THROW_DEFAULT_AXIS.y + 2.4 * wobble(12),
    z: THROW_DEFAULT_AXIS.z + 2.4 * wobble(13),
  }
}

/** Seeded cruise speed (rad/ms) of the tumble. */
export function getThrowCruiseSpeed(seed: number): number {
  return THROW_BASE_CRUISE * (0.8 + 0.4 * seedUnit(seed, 14))
}

/**
 * Total tumble angle `elapsed` ms into the throw: a smooth ramp from rest
 * (closed form, so the path is frame-rate independent) times the seeded
 * cruise speed. Reduced motion keeps a constant slower spin.
 */
export function getThrowTumbleAngle(elapsedMs: number, cruise: number, reduced: boolean): number {
  const time = Math.max(0, elapsedMs)
  if (reduced) return cruise * 0.4 * time
  const ramped = time <= THROW_RAMP_MS
    ? (time * time) / (2 * THROW_RAMP_MS)
    : THROW_RAMP_MS / 2 + (time - THROW_RAMP_MS)
  return cruise * ramped
}

/** Angular speed (rad/ms) of the tumble at `elapsed` ms; feeds the landing hand-off. */
export function getThrowTumbleSpeed(elapsedMs: number, cruise: number, reduced: boolean): number {
  if (reduced) return cruise * 0.4
  const time = Math.max(0, elapsedMs)
  return time <= THROW_RAMP_MS ? (cruise * time) / THROW_RAMP_MS : cruise
}

/** Landing envelope of one commanded throw (#7234). */
export interface ThrowLanding {
  from: Quat
  axis: ThrowAxis
  angle: number
  along: number
  across: ThrowAxis
  bend: ThrowAxis | null
}

function unitAxis(axis: ThrowAxis): ThrowAxis {
  const length = Math.hypot(axis.x, axis.y, axis.z)
  if (!Number.isFinite(length) || length < 1e-9) return { x: 1, y: 0, z: 0 }
  return { x: axis.x / length, y: axis.y / length, z: axis.z / length }
}

function quatConj([x, y, z, w]: Quat): Quat {
  return [-x, -y, -z, w]
}

/** Begin from the actual world-space tangent, not merely its speed. */
export function beginThrowLanding(
  from: Quat,
  target: FaceRotation,
  incomingSpeed: number,
  tumbleAxis: ThrowAxis,
  coin = false,
): ThrowLanding {
  let relative = quatMul(quatFromEuler(target), quatConj(from))
  if (relative[3] < 0) relative = [-relative[0], -relative[1], -relative[2], -relative[3]]
  const sinHalf = Math.hypot(relative[0], relative[1], relative[2])
  const tumble = unitAxis(tumbleAxis)
  const coincident = sinHalf < 1e-8
  const speed = Number.isFinite(incomingSpeed) ? Math.max(0, incomingSpeed) : 0
  let axis = coincident ? tumble : unitAxis({ x: relative[0], y: relative[1], z: relative[2] })
  let angle = coincident ? 0 : 2 * Math.atan2(sinHalf, relative[3])
  let dot = axis.x * tumble.x + axis.y * tumble.y + axis.z * tumble.z
  // Steer across a nearly perpendicular path instead of adding a long wrap.
  if (speed > 0 && dot < -0.75) {
    axis = { x: -axis.x, y: -axis.y, z: -axis.z }
    angle = 2 * Math.PI - angle
    dot = -dot
  }
  // A moving coin at exactly its target can only continue without reversing
  // by completing the ongoing flip. A solid can curve back in another axis.
  if (coin && coincident && speed > 0) angle = 2 * Math.PI
  const impulse = SPIN_DURATION_MS * speed
  const along = Math.min(1, Math.max(0, dot)) * impulse
  const across = {
    x: impulse * tumble.x - along * axis.x,
    y: impulse * tumble.y - along * axis.y,
    z: impulse * tumble.z - along * axis.z,
  }
  const bend = angle === 0 && !coin
    ? unitAxis(Math.abs(tumble.x) < 0.9
      ? { x: 0, y: tumble.z, z: -tumble.y }
      : { x: -tumble.z, y: 0, z: tumble.x })
    : null
  return { from, axis, angle, along, across, bend }
}

/** Monotone phase with the requested initial slope and zero final speed. */
function landingProgress(t: number, slope: number): number {
  if (slope > 2) return 1 - (1 - t) ** slope
  return slope * t + (3 - 2 * slope) * t * t + (slope - 2) * t * t * t
}

export function getThrowLandingRotation(
  landing: ThrowLanding,
  target: FaceRotation,
  progress: number,
): FaceRotation {
  if (progress >= 1) return target
  const t = Math.max(0, progress)
  const { axis, angle, along, across, bend } = landing
  const turn = angle > 0
    ? angle * landingProgress(t, along / angle)
    : along * t * (1 - t) ** Math.max(2, along)
  // The perpendicular component starts at the incoming world tangent,
  // then tapers to zero as the die approaches the commanded face.
  const shear = t * (1 - t) ** Math.max(2, Math.hypot(across.x, across.y, across.z) / 0.8)
  const coincidentBend = bend ? 30 * t * t * (1 - t) ** 3 : 0
  const vector = {
    x: axis.x * turn + across.x * shear + (bend?.x ?? 0) * coincidentBend,
    y: axis.y * turn + across.y * shear + (bend?.y ?? 0) * coincidentBend,
    z: axis.z * turn + across.z * shear + (bend?.z ?? 0) * coincidentBend,
  }
  return quatToEuler(quatMul(quatAxisAngle(vector, Math.hypot(vector.x, vector.y, vector.z)), landing.from))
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
