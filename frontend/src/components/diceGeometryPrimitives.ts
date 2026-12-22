/** Shared tuple types, triangle helpers and hero-camera bounds for the die geometry. */
export type Vector3Tuple = [number, number, number]
export type Vector2Tuple = [number, number]

export const HERO_CAMERA_MIN_DISTANCE = 1.5
export const HERO_CAMERA_MAX_DISTANCE = 12

/** Bound a hero camera distance to the framed range every solid stays inside. */
export function clampHeroCameraDistance(distance: number): number {
  return Math.max(HERO_CAMERA_MIN_DISTANCE, Math.min(HERO_CAMERA_MAX_DISTANCE, distance))
}

export function normalize(v: Vector3Tuple): Vector3Tuple {
  const len = Math.sqrt(v[0] * v[0] + v[1] * v[1] + v[2] * v[2])
  return [v[0] / len, v[1] / len, v[2] / len]
}

export function addTriangle(
  verts: number[],
  uvs: number[],
  inds: number[],
  v0: Vector3Tuple,
  v1: Vector3Tuple,
  v2: Vector3Tuple,
  uv0: Vector2Tuple,
  uv1: Vector2Tuple,
  uv2: Vector2Tuple,
): void {
  const idx = verts.length / 3
  verts.push(v0[0], v0[1], v0[2])
  verts.push(v1[0], v1[1], v1[2])
  verts.push(v2[0], v2[1], v2[2])
  uvs.push(uv0[0], uv0[1])
  uvs.push(uv1[0], uv1[1])
  uvs.push(uv2[0], uv2[1])
  inds.push(idx, idx + 1, idx + 2)
}
