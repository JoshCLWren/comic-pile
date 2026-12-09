import { describe, expect, it } from 'vitest'
import {
  multiplyMatrices,
  projectFace,
  quadToMatrix3d,
  type FaceFrame,
  type Vec2,
} from '../components/diceArtProjection'
import { applyMatrix3d } from './diceArtTestHelpers'

const IDENTITY = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]

describe('quadToMatrix3d', () => {
  it('maps the image box corners exactly onto an arbitrary projective quad', () => {
    const quad: [Vec2, Vec2, Vec2, Vec2] = [[10, 20], [90, 5], [110, 95], [-5, 70]]
    const matrix = quadToMatrix3d(quad, 128)
    expect(matrix).not.toBeNull()
    const mapped = [[0, 0], [128, 0], [128, 128], [0, 128]].map(([x, y]) => applyMatrix3d(matrix ?? '', x, y))
    mapped.forEach(([x, y], i) => {
      expect(x).toBeCloseTo(quad[i][0], 4)
      expect(y).toBeCloseTo(quad[i][1], 4)
    })
  })

  it('returns null for a collapsed quad', () => {
    expect(quadToMatrix3d([[1, 1], [1, 1], [1, 1], [1, 1]], 128)).toBeNull()
  })
})

describe('projectFace', () => {
  const frame: FaceFrame = {
    face: 1,
    center: [0, 0, 0],
    normal: [0, 0, 1],
    axisU: [1, 0, 0],
    axisV: [0, 1, 0],
    radius: 1,
    outline: [[-1, -1], [1, -1], [1, 1], [-1, 1]],
  }
  // Camera 4 units down +z looking at the origin, orthographic-ish unit scale.
  const view = {
    modelView: multiplyMatrices([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, -4, 1], IDENTITY),
    projection: [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, -1, -1, 0, 0, -0.2, 0],
    width: 200,
    height: 200,
  }

  it('projects an upright front face with the image top-left at screen top-left', () => {
    const projected = projectFace(frame, view)
    expect(projected?.facing).toBeCloseTo(1, 6)
    const corners = projected?.corners
    expect(corners).toBeDefined()
    if (!corners) return
    const [tl, tr, br, bl] = corners
    expect(tl[0]).toBeLessThan(tr[0])
    expect(tl[1]).toBeLessThan(bl[1])
    expect(br[0]).toBeGreaterThan(bl[0])
  })

  it('reports a back face as facing away', () => {
    const projected = projectFace({ ...frame, normal: [0, 0, -1] }, view)
    expect(projected?.facing).toBeCloseTo(-1, 6)
  })

  it('returns null when the box crosses the camera plane', () => {
    const behind = { ...view, modelView: multiplyMatrices([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 1, 1], IDENTITY) }
    expect(projectFace(frame, behind)).toBeNull()
  })
})
