import type { DiceFaceArt } from './diceTypes'
import type { NumberNormals } from './diceComicAtlas'
import type { FaceRotation } from './diceProjection'
import * as THREE from 'three'
import { getSettledFaceRotation } from './diceMotion'
import type { FaceFrame } from './diceArtProjection'

/**
 * Brisk idle showcase budget (#6046 owner regression): a readable hold of
 * ~300–500 ms followed by a ~350–500 ms fluid transition, retuned from the
 * reported sluggish 950 ms hold / 850 ms transition stop-and-start slideshow.
 */
export const SHOWCASE_DWELL_MS = 400
export const SHOWCASE_TRANSITION_MS = 400
const STEP = SHOWCASE_DWELL_MS + SHOWCASE_TRANSITION_MS

/** Visit every occupied physical face exactly once; never alter the roll pool. */
export function getShowcaseOrder(
  art: readonly DiceFaceArt[] | null,
  sides: number,
  normals: NumberNormals | null,
): number[] {
  const remaining = [...new Set((art ?? []).map((entry) => entry.face))]
    .filter((face) => Number.isInteger(face) && face >= 1 && face <= sides)
    .sort((a, b) => a - b)
  const order: number[] = []
  while (remaining.length > 0) {
    const previous = normals?.get(order[order.length - 1])
    let best = 0
    let bestScore = -Infinity
    if (previous && sides !== 2) {
      remaining.forEach((face, index) => {
        const normal = normals?.get(face)
        if (!normal) return
        const score = previous.x * normal.x + previous.y * normal.y + previous.z * normal.z
        if (score > bestScore) {
          best = index
          bestScore = score
        }
      })
    }
    order.push(...remaining.splice(best, 1))
  }
  return order
}

/** Smoothly visit upright face targets, including both ends of the d2. */
export function getShowcaseFrame(
  elapsed: number,
  order: readonly number[],
  sides: number,
  normals: NumberNormals | null,
  frames?: ReadonlyMap<number, FaceFrame>,
) {
  const time = Math.max(0, elapsed)
  const count = Math.max(1, order.length)
  const index = Math.floor(time / STEP) % count
  const face = order[index] ?? 1
  const next = order[(index + 1) % count] ?? face
  const from = getSettledFaceRotation(face, sides, normals, frames)
  const to = getSettledFaceRotation(next, sides, normals, frames)
  const progress = Math.max(0, Math.min(1, (time % STEP - SHOWCASE_DWELL_MS) / SHOWCASE_TRANSITION_MS))
  const t = progress * progress * (3 - 2 * progress)
  // Shortest-path quaternion interpolation keeps the presented pose continuous
  // across dwell/transition and cycle boundaries; endpoints stay exact so the
  // d2 binary flip and every solid's settled face are preserved.
  if (t === 0 || t === 1 || sides === 2) {
    return { face: progress < 0.5 ? face : next, rotation: t === 0 ? from : t === 1 ? to :
      { x: from.x + (to.x - from.x) * t, y: 0, z: 0 } }
  }
  const fromQuaternion = new THREE.Quaternion().setFromEuler(new THREE.Euler(from.x, from.y, from.z))
  const toQuaternion = new THREE.Quaternion().setFromEuler(new THREE.Euler(to.x, to.y, to.z))
  const slerpQuaternion = fromQuaternion.slerp(toQuaternion, t)
  const settledRotation = new THREE.Euler().setFromQuaternion(slerpQuaternion)
  return {
    face: progress < 0.5 ? face : next,
    rotation: {
      x: settledRotation.x,
      y: settledRotation.y,
      z: settledRotation.z,
    },
  }
}

/** Camera-facing score for Three.js's default XYZ Euler rotation. */
export function getFocusedFace(
  order: readonly number[],
  sides: number,
  normals: NumberNormals | null,
  rotation: FaceRotation,
): number | null {
  if (order.length === 0) return null
  const { x, y, z } = rotation
  const a = Math.cos(x), b = Math.sin(x), c = Math.cos(y), d = Math.sin(y)
  const e = Math.cos(z), f = Math.sin(z)
  const zx = b * f - a * e * d
  const zy = b * e + a * f * d
  const zz = a * c
  let best = order[0]
  let score = -Infinity
  for (const face of order) {
    const normal = sides === 2 ? { x: 0, y: 0, z: face === 1 ? 1 : -1 } : normals?.get(face)
    if (!normal) continue
    const facing = zx * normal.x + zy * normal.y + zz * normal.z
    if (facing > score) {
      best = face
      score = facing
    }
  }
  return best
}

/** How long a warm denomination switch eases the carried pose into the showcase (#6965). */
export const WARM_SWITCH_BLEND_MS = SHOWCASE_TRANSITION_MS

/** The pose a die presented when its geometry was rebuilt, and how far the blend has run. */
export interface CarriedPose {
  from: FaceRotation
  elapsed: number
}

/**
 * Ease the pose carried across a denomination rebuild into the new solid's
 * showcase frame (#6965). Without this the first showcase frame of the new
 * geometry replaced the carried pose outright and the die snapped. Returns
 * null once the blend has finished, so the caller hands over to the showcase.
 */
export function advanceCarriedPose(carry: CarriedPose, target: FaceRotation, deltaMs: number): FaceRotation | null {
  carry.elapsed += Math.max(0, deltaMs)
  const progress = Math.min(1, carry.elapsed / WARM_SWITCH_BLEND_MS)
  if (progress >= 1) return null
  const t = progress * progress * (3 - 2 * progress)
  const from = new THREE.Quaternion().setFromEuler(new THREE.Euler(carry.from.x, carry.from.y, carry.from.z))
  const to = new THREE.Quaternion().setFromEuler(new THREE.Euler(target.x, target.y, target.z))
  const blended = new THREE.Euler().setFromQuaternion(from.slerp(to, t))
  return { x: blended.x, y: blended.y, z: blended.z }
}
