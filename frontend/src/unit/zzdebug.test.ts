import { describe, expect, it } from 'vitest'
import { matMul, planeMatrix, projectFace, quadToMatrix3d, type FaceFrame } from '../components/diceArtProjection'
import { applyMatrix3d } from './diceArtTestHelpers'

const IDENTITY = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]

describe('debug', () => {
  it('prints matrices', () => {
    const frame: FaceFrame = {
      face: 1,
      center: [0, 0, 0],
      normal: [0, 0, 1],
      axisU: [1, 0, 0],
      axisV: [0, 1, 0],
      radius: 0.5,
      outline: [[-1, -1], [1, -1], [1, 1], [-1, 1]],
    }
    const modelView = matMul([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 4, 1], IDENTITY)
    const view = { modelView, projection: IDENTITY, width: 200, height: 200 }
    const projected = projectFace(frame, view)!
    const viaPlane = planeMatrix(matMul(IDENTITY, modelView), frame, 128, 128)
    const viaQuad = quadToMatrix3d(projected.corners, 128)
    console.log('plane', viaPlane)
    console.log('quad ', viaQuad)
    console.log('corners', projected.corners)
    const sourceCorners: [number, number][] = [
      [0, 0],
      [128, 0],
      [128, 128],
      [0, 128],
    ]
    sourceCorners.forEach(([x, y], i) => {
      console.log(`src(${x},${y}) plane=`, applyMatrix3d(viaPlane ?? '', x, y), 'quad=', applyMatrix3d(viaQuad ?? '', x, y))
    })
    expect(true).toBe(true)
  })
})
