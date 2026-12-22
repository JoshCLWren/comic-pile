import { Quaternion, Vector3, type BufferGeometry } from 'three'
import {
  sampleThrowLandingQuaternion,
  type Quaternion as Rotation,
  type RotationVector,
  type ThrowLandingPlan,
} from './diceThrowMotion'
import {
  THROW_CONTACT_PROGRESS,
  throwViewLimit,
  deepenThrowContactFloor,
  impactAngularTime,
  type ThrowSpatialPlan,
} from './diceThrowSpatial'

/**
 * How far below its home the die can sit in this exact pose and depth before
 * any vertex leaves the canvas (#7414). The bounding sphere assumes the worst
 * corner points straight down. A die that strikes the table on a face or an
 * edge clears more room, so the real pose sets the table line.
 */
export function poseFloorDepth(
  geometry: BufferGeometry,
  rotation: Rotation,
  cameraZ: number,
  home: RotationVector,
  depth: number,
  fov = 50,
): number {
  const points = geometry.getAttribute('position')
  if (!points || points.count === 0) return 0
  const orientation = new Quaternion(rotation.x, rotation.y, rotation.z, rotation.w)
  const vertex = new Vector3()
  const limit = throwViewLimit(fov)
  let floor = Infinity
  for (let i = 0; i < points.count; i++) {
    vertex.set(points.getX(i), points.getY(i), points.getZ(i)).applyQuaternion(orientation)
    const distance = cameraZ - (home.z + depth + vertex.z)
    if (!(distance > 1e-6)) return 0
    // A vertex stays inside while its height is at least -limit * distance.
    floor = Math.min(floor, limit * distance + vertex.y + home.y)
  }
  return Number.isFinite(floor) ? Math.max(0, floor) : 0
}

/**
 * Set the landing's table line from the real pose at contact (#7414). The die
 * then strikes as low as that pose allows at that depth.
 */
export function fitThrowContactFloor(
  spatial: ThrowSpatialPlan,
  angular: ThrowLandingPlan,
  geometry: BufferGeometry,
  cameraZ: number,
  home: RotationVector,
  fov = 50,
): void {
  const at = angular.duration * THROW_CONTACT_PROGRESS
  const pose = sampleThrowLandingQuaternion(angular, impactAngularTime(at, angular.duration))
  deepenThrowContactFloor(spatial, poseFloorDepth(geometry, pose, cameraZ, home, spatial.contactDepth, fov))
}

/** Keep every landing frame inside the canvas with that frame's exact pose. */
export function keepThrowPoseInStage(
  offset: RotationVector,
  geometry: BufferGeometry,
  rotation: Rotation,
  cameraZ: number,
  home: RotationVector,
  fov = 50,
): RotationVector {
  const floor = poseFloorDepth(geometry, rotation, cameraZ, home, offset.z, fov)
  return offset.y >= -floor ? offset : { x: offset.x, y: -floor, z: offset.z }
}
