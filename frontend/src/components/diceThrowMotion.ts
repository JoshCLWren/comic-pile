import type { DiceLaunchContext } from './diceTypes'
import type { FaceRotation } from './diceProjection'

/**
 * Throw seed and rotation math (#7234). The launch context is created once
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
