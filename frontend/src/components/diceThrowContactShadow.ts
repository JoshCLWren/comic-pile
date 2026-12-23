import { Quaternion, Vector3, type BufferGeometry, type PerspectiveCamera } from 'three'
import type { Quaternion as Rotation, RotationVector } from './diceThrowMotion'
import { THROW_CONTACT_PROGRESS } from './diceThrowSpatial'

/** A short-lived occlusion shadow on the existing backdrop, not another surface or die. */
export function renderThrowContactShadow(
  shadow: HTMLDivElement,
  geometry: BufferGeometry,
  camera: PerspectiveCamera,
  viewport: { w: number; h: number },
  home: RotationVector,
  offset: RotationVector,
  rotation: Rotation,
  progress: number,
): void {
  const points = geometry.getAttribute('position')
  const anchor = new Vector3(home.x + offset.x, home.y + offset.y, home.z + offset.z)
  const orientation = new Quaternion(rotation.x, rotation.y, rotation.z, rotation.w)
  const vertex = new Vector3()
  camera.updateMatrixWorld()
  let supportX = 0
  let supportY = Infinity
  let left = Infinity
  let right = -Infinity
  // Project the actual contact pose. Keeping the receiver pinned to that
  // same point lets the viewer see the die separate from it after impact.
  for (let i = 0; i < points.count; i++) {
    vertex.set(points.getX(i), points.getY(i), points.getZ(i))
    vertex.applyQuaternion(orientation).add(anchor).project(camera)
    left = Math.min(left, vertex.x)
    right = Math.max(right, vertex.x)
    if (vertex.y < supportY) {
      supportX = vertex.x
      supportY = vertex.y
    }
  }
  if (!Number.isFinite(supportY)) return
  const width = Math.max(26, (right - left) * viewport.w * 0.24)
  const opacity = throwContactShadowOpacity(progress)
  shadow.style.width = `${width}px`
  shadow.style.opacity = String(opacity)
  shadow.style.transform = `translate3d(${supportX * viewport.w / 2 - width / 2}px, ${-supportY * viewport.h / 2 - 4}px, 0)`
  shadow.hidden = false
}

const SHADOW_START = 0.12
const SHADOW_HOLD_END = 0.52
const SHADOW_END = 0.9

/**
 * Shadow strength over the landing (#7414). It darkens fast as the die closes
 * on the table, holds while the die leaves it, then fades during the settle.
 * The die rises away from a fixed dark mark, so the eye reads the rebound.
 */
export function throwContactShadowOpacity(progress: number): number {
  if (progress <= SHADOW_START || progress >= SHADOW_END) return 0
  if (progress <= THROW_CONTACT_PROGRESS) {
    return ((progress - SHADOW_START) / (THROW_CONTACT_PROGRESS - SHADOW_START)) ** 2
  }
  if (progress <= SHADOW_HOLD_END) return 1
  return (SHADOW_END - progress) / (SHADOW_END - SHADOW_HOLD_END)
}
