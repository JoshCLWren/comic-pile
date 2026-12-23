import * as THREE from 'three'
import type { FaceFrame } from './diceArtProjection'
import { addTriangle, type Vector2Tuple, type Vector3Tuple } from './diceGeometryPrimitives'
import { getUVForNumber, type DiceAtlasLayout } from './diceUv'

/**
 * The four-sided die is a long bar (#7930). It has four sides, one for each
 * comic, and a long point at each end that it cannot rest on, so one side is
 * always plainly on top.
 */
const HALF_WIDTH = 0.4
const HALF_LENGTH = 0.6
const POINT = 1.22

/** Turn a point of the first side around the bar to another side. */
function onSide(side: number, [x, y, z]: Vector3Tuple): Vector3Tuple {
  const turns: Vector3Tuple[] = [[x, y, z], [z, y, -x], [-x, y, -z], [-z, y, x]]
  return turns[side]
}

export function createD4Geometry({ cols, rows, uvInset }: DiceAtlasLayout): THREE.BufferGeometry {
  const verts: number[] = []
  const uvs: number[] = []
  const inds: number[] = []
  // The points show the border material when a side has no cover to mirror.
  const border: Vector2Tuple = [uvInset / (2 * cols), 1 - uvInset / (2 * rows)]

  for (let side = 0; side < 4; side += 1) {
    const at = (x: number, y: number, z = HALF_WIDTH) => onSide(side, [x, y, z])
    const corners = [
      at(-HALF_WIDTH, -HALF_LENGTH), at(HALF_WIDTH, -HALF_LENGTH), at(HALF_WIDTH, HALF_LENGTH), at(-HALF_WIDTH, HALF_LENGTH),
    ]
    const tile = getUVForNumber(side + 1, cols, rows, uvInset)
    // A side is taller than its tile: use a strip of it, so a numeral keeps its shape.
    const middle = (tile.u0 + tile.u1) / 2
    const strip = ((tile.u1 - tile.u0) / 2) * (HALF_WIDTH / HALF_LENGTH)
    const uv: Vector2Tuple[] = [
      [middle - strip, tile.v0], [middle + strip, tile.v0], [middle + strip, tile.v1], [middle - strip, tile.v1],
    ]
    addTriangle(verts, uvs, inds, corners[0], corners[1], corners[2], uv[0], uv[1], uv[2])
    addTriangle(verts, uvs, inds, corners[0], corners[2], corners[3], uv[0], uv[2], uv[3])
    addTriangle(verts, uvs, inds, corners[3], corners[2], at(0, POINT, 0), border, border, border)
    addTriangle(verts, uvs, inds, corners[1], corners[0], at(0, -POINT, 0), border, border, border)
  }

  const geometry = new THREE.BufferGeometry()
  geometry.setAttribute('position', new THREE.BufferAttribute(new Float32Array(verts), 3))
  geometry.setAttribute('uv', new THREE.BufferAttribute(new Float32Array(uvs), 2))
  geometry.setIndex(new THREE.BufferAttribute(new Uint16Array(inds), 1))
  geometry.computeVertexNormals()
  return geometry
}

/** A surface that continues the cover of a face, folded back at their shared edge. */
export interface MirrorFrame extends FaceFrame {
  /** Edge of the cover that meets the face. */
  from: 'top' | 'bottom'
}

/** Both points of every side, dressed in that side's own cover. */
export function d4MirrorFrames(): ReadonlyMap<number, readonly MirrorFrame[]> {
  const rise = POINT - HALF_LENGTH
  const height = Math.hypot(rise, HALF_WIDTH)
  // The box around a point's triangle, seen straight on, about its middle.
  const radius = Math.max(HALF_WIDTH, height / 2)
  const [across, tall] = [HALF_WIDTH / radius, height / 2 / radius]
  const frames = new Map<number, readonly MirrorFrame[]>()
  for (let side = 0; side < 4; side += 1) {
    frames.set(side + 1, (['top', 'bottom'] as const).map((from) => {
      const end = from === 'top' ? 1 : -1
      return {
        face: side + 1,
        from,
        center: onSide(side, [0, end * (HALF_LENGTH + rise / 2), HALF_WIDTH / 2]),
        normal: onSide(side, [0, (end * HALF_WIDTH) / height, rise / height]),
        axisU: onSide(side, [1, 0, 0]),
        // Up the cover is down the point: that is the mirror.
        axisV: onSide(side, [0, -rise / height, (end * HALF_WIDTH) / height]),
        radius,
        outline: [[-across, end * tall], [across, end * tall], [0, -end * tall]],
      }
    }))
  }
  return frames
}
