import { describe, expect, it } from 'vitest'
import {
  getFaceBox,
  getArtFaceRotation,
  multiplyMatrices,
  orientFaceArtFrame,
  planeMatrix,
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

describe('direct face projection', () => {
  const frame: FaceFrame = {
    face: 1, center: [0, 0, 0], normal: [0, 0, 1],
    axisU: [1, 0, 0], axisV: [0, 1, 0], radius: 1,
    outline: [[-1, -1], [1, -1], [1, 1], [-1, 1]],
  }

  it.each([0, 0.2, 0.6, 1.1])('matches the previous perspective mapping at rotation %s', (angle) => {
    const cos = Math.cos(angle), sin = Math.sin(angle)
    const modelView = [cos, 0, -sin, 0, 0, 1, 0, 0, sin, 0, cos, 0, 0, 0, -4, 1]
    const projection = [1.5, 0, 0, 0, 0, 2, 0, 0, 0, 0, -1, -1, 0, 0, -0.2, 0]
    const view = { modelView, projection, width: 640, height: 480 }
    const projected = projectFace(frame, view)
    expect(projected).not.toBeNull()
    if (!projected) return
    const clip = multiplyMatrices(projection, modelView)
    const box = getFaceBox(frame, 1, 128)
    const reference = quadToMatrix3d(projected.corners, 128)
    expect(reference).not.toBeNull()
    // The art-layer root is centered at (width/2 + offsetX, height/2 + offsetY) and sized
    // to the viewport, so its top-left origin is at (offsetX, offsetY) in viewport coords.
    // planeMatrix must return image-local coordinates relative to that root origin:
    // absolute projected viewport coords minus the root's top-left offset.
    for (const [offsetX, offsetY] of [[0, 0], [12.34, -56.78]]) {
      const direct = planeMatrix(clip, frame, box, 640, 480, 128, offsetX, offsetY)
      expect(direct).not.toBeNull()
      for (const [x, y] of [[0, 0], [128, 0], [128, 128], [0, 128], [64, 64], [17, 93]]) {
        const actual = applyMatrix3d(direct ?? '', x, y)
        const expectedAbs = applyMatrix3d(reference ?? '', x, y)
        expect(actual[0]).toBeCloseTo(expectedAbs[0] - offsetX, 4)
        expect(actual[1]).toBeCloseTo(expectedAbs[1] - offsetY, 4)
      }
    }
  })

  it('rejects an invalid plane', () => {
    expect(planeMatrix(IDENTITY, { ...frame, radius: 0 }, getFaceBox(frame, 1, 128), 640, 480, 128)).toBeNull()
  })

  it('fixes triangular art to a broad upper edge with a proportional inset box', () => {
    const triangle = orientFaceArtFrame({ ...frame, outline: [[-1, -0.5], [1, -0.5], [0, 0.8]] })
    expect(triangle.axisV[1]).toBe(-1)
    expect(triangle.outline.filter((p) => p[1] === 0.5)).toHaveLength(2)
    const box = getFaceBox(triangle, 0.93, 128)
    expect(box.top).toBeCloseTo(0.5 * 0.93)
    expect(box.width / box.height).toBeCloseTo(2 / 1.3)
    expect(box.clip).toContain('0.0000%')
    const rotation = getArtFaceRotation(triangle)
    expect(Math.abs(rotation.z)).toBeCloseTo(Math.PI)
    expect(orientFaceArtFrame(triangle)).toEqual(triangle)
  })
})
