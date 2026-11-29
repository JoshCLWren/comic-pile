import type { Vec2 } from '../components/diceArtProjection'

/** Apply a `matrix3d(...)` string to a 2D point, including the perspective divide. */
export function applyMatrix3d(matrix: string, x: number, y: number): Vec2 {
  const m = matrix.slice('matrix3d('.length, -1).split(',').map(Number)
  const w = m[3] * x + m[7] * y + m[15]
  return [(m[0] * x + m[4] * y + m[12]) / w, (m[1] * x + m[5] * y + m[13]) / w]
}
