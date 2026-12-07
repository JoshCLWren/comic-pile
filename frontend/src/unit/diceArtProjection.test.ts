import { describe, expect, it } from 'vitest'
import {
  getFaceArtCrop,
  matMul,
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

describe('planeMatrix', () => {
  const frame: FaceFrame = {
    face: 1,
    center: [0, 0, 0],
    normal: [0, 0, 1],
    axisU: [1, 0, 0],
    axisV: [0, 1, 0],
    radius: 0.5,
    outline: [[-1, -1], [1, -1], [1, 1], [-1, 1]],
  }
  // Camera 4 units down +z looking at the origin, orthographic-ish unit scale.
  const modelView = matMul([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 4, 1], IDENTITY)
  const view = {
    modelView,
    projection: IDENTITY,
    width: 200,
    height: 200,
  }

  it('maps the source box onto the projected quad exactly like quadToMatrix3d', () => {
    const projected = projectFace(frame, view)
    expect(projected).not.toBeNull()
    const viaPlane = planeMatrix(matMul(IDENTITY, modelView), frame, 128, 128)
    const viaQuad = quadToMatrix3d(projected!.corners, 128)
    expect(viaPlane).not.toBeNull()
    expect(viaQuad).not.toBeNull()
    const sourceCorners: [number, number][] = [
      [0, 0],
      [128, 0],
      [128, 128],
      [0, 128],
    ]
    sourceCorners.forEach(([x, y], i) => {
      const fromPlane = applyMatrix3d(viaPlane ?? '', x, y)
      const fromQuad = applyMatrix3d(viaQuad ?? '', x, y)
      expect(fromPlane[0]).toBeCloseTo(fromQuad[0], 6)
      expect(fromPlane[1]).toBeCloseTo(fromQuad[1], 6)
      // The plane matrix must land the box corners on the projected quad corners.
      expect(fromPlane[0]).toBeCloseTo(projected!.corners[i][0], 6)
      expect(fromPlane[1]).toBeCloseTo(projected!.corners[i][1], 6)
    })
  })

  it('returns null for a degenerate frame', () => {
    expect(planeMatrix(IDENTITY, { ...frame, radius: 0 }, 128, 128)).toBeNull()
  })
})

describe('orientFaceArtFrame', () => {
  const square: FaceFrame = {
    face: 1,
    center: [0, 0, 0],
    normal: [0, 0, 1],
    axisU: [1, 0, 0],
    axisV: [0, 1, 0],
    radius: 0.5,
    outline: [[-1, -1], [1, -1], [1, 1], [-1, 1]],
  }
  const triangleApexUp: FaceFrame = {
    ...square,
    face: 4,
    outline: [[-1, -1], [1, -1], [0, 1]],
  }
  const triangleBroadTop: FaceFrame = {
    ...square,
    face: 4,
    outline: [[-1, 1], [1, 1], [0, -1]],
  }

  it('keeps flat-top faces and already-upright pointed faces stable', () => {
    expect(orientFaceArtFrame(square)).toEqual(square)
    expect(orientFaceArtFrame(triangleApexUp)).toEqual(triangleApexUp)
    expect(orientFaceArtFrame(triangleBroadTop)).toEqual(triangleBroadTop)
  })

  it('rotates a pointed face 180 degrees to put its broad top edge at the top', () => {
    const oriented = orientFaceArtFrame(triangleApexUp)
    expect(oriented.face).toBe(4)
    // Broad edge was at -v; both axes negate together to preserve handedness.
    expect(oriented.axisU).toEqual([-1, 0, 0])
    expect(oriented.axisV).toEqual([0, -1, 0])
    expect(oriented.outline).toEqual([
      [1, 1],
      [-1, 1],
      [0, -1],
    ])
  })
})

describe('getFaceArtCrop', () => {
  const square: FaceFrame = {
    face: 1,
    center: [0, 0, 0],
    normal: [0, 0, 1],
    axisU: [1, 0, 0],
    axisV: [0, 1, 0],
    radius: 0.5,
    outline: [[-1, -1], [1, -1], [1, 1], [-1, 1]],
  }
  const smallTriangle: FaceFrame = {
    ...square,
    face: 4,
    outline: [[-0.5, -0.5], [0.5, -0.5], [0, 0.5]],
  }

  it('uses the full source window for a flat face and preserves its aspect', () => {
    const crop = getFaceArtCrop(square, 400, 800)
    expect(crop).toEqual({ u: 0, v: 0, width: 400, height: 800 })
  })

  it('top-aligns a pointed face crop to its broad top edge and preserves the source aspect', () => {
    const crop = getFaceArtCrop(orientFaceArtFrame({
      ...square,
      face: 4,
      outline: [[-1, -1], [1, -1], [0, 1]],
    }), 400, 800)
    expect(crop).toEqual({ u: 0, v: 0, width: 400, height: 800 })
  })

  it('derives the window from the polygon inset bounds, not an always-centered square', () => {
    const crop = getFaceArtCrop(smallTriangle, 400, 800)
    // Inset half-extent is 0.5 of the face height: a fifth of the source.
    expect(crop).toEqual({ u: 100, v: 200, width: 200, height: 400 })
  })
})
