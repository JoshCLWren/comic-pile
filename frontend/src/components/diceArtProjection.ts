/**
 * Pure projection math for the DOM cover-art layer (#6104).
 *
 * The die stays a three.js mesh for geometry, lighting and motion. Cover art is
 * never uploaded to WebGL or drawn to a canvas (that needs CORS-readable pixels,
 * which the cover CDN does not send). Instead each face's cover is an ordinary
 * image element placed with a CSS `matrix3d` that is the homography from the image
 * box to the face's projected screen quad, recomputed every frame.
 *
 * Everything here uses plain numbers and column-major 4x4 arrays (three.js
 * `Matrix4.elements`), so it needs no WebGL and is directly unit-testable.
 */

export type Vec3 = [number, number, number]
export type Vec2 = [number, number]

/** A numbered face reduced to a plane frame plus its outline in that frame. */
export interface FaceFrame {
  face: number
  /** Face centre in mesh-local space. */
  center: Vec3
  /** Outward unit normal in mesh-local space. */
  normal: Vec3
  /** Unit in-plane axis along the face's +u (atlas) direction, so art matches the numeral. */
  axisU: Vec3
  /** Unit in-plane axis along the face's +v (atlas "up") direction. */
  axisV: Vec3
  /** Half-extent of the square image box in the plane. */
  radius: number
  /** Face outline as (u, v) offsets from the centre, divided by `radius`, in [-1, 1]. */
  outline: Vec2[]
}

/** Projection inputs for one frame, all column-major. */
export interface FrameProjection {
  /** camera.matrixWorldInverse * mesh.matrixWorld */
  modelView: ArrayLike<number>
  projection: ArrayLike<number>
  width: number
  height: number
}

export interface ProjectedFace {
  /** Screen-space (px) corners of the image box: top-left, top-right, bottom-right, bottom-left. */
  corners: [Vec2, Vec2, Vec2, Vec2]
  /** Cosine between the face normal and the direction to the camera. */
  facing: number
}

const sub = (a: Vec3, b: Vec3): Vec3 => [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
const add = (a: Vec3, b: Vec3): Vec3 => [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
const dot = (a: Vec3, b: Vec3): number => a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
const scale = (a: Vec3, s: number): Vec3 => [a[0] * s, a[1] * s, a[2] * s]
const cross = (a: Vec3, b: Vec3): Vec3 => [
  a[1] * b[2] - a[2] * b[1],
  a[2] * b[0] - a[0] * b[2],
  a[0] * b[1] - a[1] * b[0],
]
const length = (a: Vec3): number => Math.hypot(a[0], a[1], a[2])
const negate = (a: Vec3): Vec3 => [0 - a[0], 0 - a[1], 0 - a[2]]

function unit(a: Vec3): Vec3 | null {
  const len = length(a)
  return len > 1e-9 ? scale(a, 1 / len) : null
}

/** Column-major 4x4 product `a * b`. */
export function multiplyMatrices(a: ArrayLike<number>, b: ArrayLike<number>): number[] {
  const out = new Array<number>(16).fill(0)
  for (let col = 0; col < 4; col++) {
    for (let row = 0; row < 4; row++) {
      let sum = 0
      for (let k = 0; k < 4; k++) sum += a[k * 4 + row] * b[col * 4 + k]
      out[col * 4 + row] = sum
    }
  }
  return out
}

function transformPoint(m: ArrayLike<number>, p: Vec3): [number, number, number, number] {
  return [
    m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
    m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
    m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
    m[3] * p[0] + m[7] * p[1] + m[11] * p[2] + m[15],
  ]
}

function transformDirection(m: ArrayLike<number>, d: Vec3): Vec3 {
  return [
    m[0] * d[0] + m[4] * d[1] + m[8] * d[2],
    m[1] * d[0] + m[5] * d[1] + m[9] * d[2],
    m[2] * d[0] + m[6] * d[1] + m[10] * d[2],
  ]
}

function convexHull(points: Vec2[]): Vec2[] {
  const sorted = [...points].sort((p, q) => p[0] - q[0] || p[1] - q[1])
  if (sorted.length < 3) return sorted
  const turn = (o: Vec2, a: Vec2, b: Vec2) =>
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
  const build = (input: Vec2[]): Vec2[] => {
    const chain: Vec2[] = []
    for (const point of input) {
      while (chain.length >= 2 && turn(chain[chain.length - 2], chain[chain.length - 1], point) <= 0) chain.pop()
      chain.push(point)
    }
    chain.pop()
    return chain
  }
  return [...build(sorted), ...build([...sorted].reverse())]
}

interface FaceAccumulator {
  anchor: { normal: Vec3; area: number; u: Vec3; v: Vec3 } | null
  triangles: Array<{ points: [Vec3, Vec3, Vec3]; normal: Vec3; area: number }>
}

interface GeometryAttributes {
  position: { getX(i: number): number; getY(i: number): number; getZ(i: number): number }
  uv: { getX(i: number): number; getY(i: number): number }
  index: { count: number; getX(i: number): number } | null
  triangleCount: number
}

/**
 * Reduce an atlas-mapped geometry to one plane frame per numbered face.
 *
 * Faces are recovered from the same UV tile lookup the renderer uses for the
 * winner orientation. Triangles whose normal strays from the face's dominant
 * normal (a coin's raised shoulder, for example) are not part of the art
 * surface. `minAlignment` is lowered for the curved quad-sphere dice.
 */
export function buildFaceFrames(
  geometry: GeometryAttributes,
  faceForUv: (u: number, v: number) => number,
  minAlignment = 0.9,
): Map<number, FaceFrame> {
  const { position, uv, index, triangleCount } = geometry
  const groups = new Map<number, FaceAccumulator>()

  for (let t = 0; t < triangleCount; t++) {
    const ids = [0, 1, 2].map((k) => (index ? index.getX(t * 3 + k) : t * 3 + k))
    const points = ids.map((i): Vec3 => [position.getX(i), position.getY(i), position.getZ(i)])
    const uvs = ids.map((i): Vec2 => [uv.getX(i), uv.getY(i)])
    const edge1 = sub(points[1], points[0])
    const edge2 = sub(points[2], points[0])
    const areaVector = cross(edge1, edge2)
    const area = length(areaVector) / 2
    const normal = unit(areaVector)
    if (!normal || area < 1e-9) continue

    const du1 = uvs[1][0] - uvs[0][0]
    const dv1 = uvs[1][1] - uvs[0][1]
    const du2 = uvs[2][0] - uvs[0][0]
    const dv2 = uvs[2][1] - uvs[0][1]
    const det = du1 * dv2 - du2 * dv1
    const face = faceForUv((uvs[0][0] + uvs[1][0] + uvs[2][0]) / 3, (uvs[0][1] + uvs[1][1] + uvs[2][1]) / 3)
    const group = groups.get(face) ?? { anchor: null, triangles: [] }
    groups.set(face, group)
    group.triangles.push({ points: [points[0], points[1], points[2]], normal, area })

    if (Math.abs(det) < 1e-12 || (group.anchor && group.anchor.area >= area)) continue
    // Tangent space: world direction of increasing u and v across this triangle.
    const axisU = unit([
      (edge1[0] * dv2 - edge2[0] * dv1) / det,
      (edge1[1] * dv2 - edge2[1] * dv1) / det,
      (edge1[2] * dv2 - edge2[2] * dv1) / det,
    ])
    const axisV = unit([
      (edge2[0] * du1 - edge1[0] * du2) / det,
      (edge2[1] * du1 - edge1[1] * du2) / det,
      (edge2[2] * du1 - edge1[2] * du2) / det,
    ])
    if (axisU && axisV) group.anchor = { normal, area, u: axisU, v: axisV }
  }

  const frames = new Map<number, FaceFrame>()
  for (const [face, group] of groups) {
    const anchor = group.anchor
    if (!anchor) continue
    const surface = group.triangles.filter((tri) => dot(tri.normal, anchor.normal) >= minAlignment)
    let weighted: Vec3 = [0, 0, 0]
    const vertices: Vec3[] = []
    for (const tri of surface) {
      weighted = [
        weighted[0] + tri.normal[0] * tri.area,
        weighted[1] + tri.normal[1] * tri.area,
        weighted[2] + tri.normal[2] * tri.area,
      ]
      vertices.push(...tri.points)
    }
    const normal = unit(weighted)
    if (!normal || vertices.length === 0) continue

    const center = scale(
      vertices.reduce<Vec3>((sum, p) => [sum[0] + p[0], sum[1] + p[1], sum[2] + p[2]], [0, 0, 0]),
      1 / vertices.length,
    )
    const flat = (axis: Vec3): Vec3 => sub(axis, scale(normal, dot(axis, normal)))
    const axisU = unit(flat(anchor.u))
    const axisVRaw = axisU ? unit(sub(flat(anchor.v), scale(axisU, dot(flat(anchor.v), axisU)))) : null
    if (!axisU || !axisVRaw) continue

    const local = vertices.map((p): Vec2 => {
      const offset = sub(p, center)
      return [dot(offset, axisU), dot(offset, axisVRaw)]
    })
    const radius = Math.max(...local.map(([a, b]) => Math.max(Math.abs(a), Math.abs(b))))
    if (radius < 1e-9) continue
    frames.set(face, {
      face,
      center,
      normal,
      axisU,
      axisV: axisVRaw,
      radius,
      outline: convexHull(local).map(([a, b]): Vec2 => [a / radius, b / radius]),
    })
  }
  return frames
}

/**
 * Project a face's image box to screen pixels and report how directly it faces
 * the camera. Returns null when the box straddles the camera plane.
 */
export function projectFace(frame: FaceFrame, view: FrameProjection): ProjectedFace | null {
  const { modelView, projection, width, height } = view
  const corner = (a: number, b: number): Vec2 | null => {
    const p: Vec3 = [
      frame.center[0] + frame.axisU[0] * a * frame.radius + frame.axisV[0] * b * frame.radius,
      frame.center[1] + frame.axisU[1] * a * frame.radius + frame.axisV[1] * b * frame.radius,
      frame.center[2] + frame.axisU[2] * a * frame.radius + frame.axisV[2] * b * frame.radius,
    ]
    const eye = transformPoint(modelView, p)
    const clip = transformPoint(projection, [eye[0], eye[1], eye[2]])
    if (!(clip[3] > 1e-6)) return null
    return [(clip[0] / clip[3] * 0.5 + 0.5) * width, (-clip[1] / clip[3] * 0.5 + 0.5) * height]
  }
  const tl = corner(-1, 1)
  const tr = corner(1, 1)
  const br = corner(1, -1)
  const bl = corner(-1, -1)
  if (!tl || !tr || !br || !bl) return null

  const eyeCenter = transformPoint(modelView, frame.center)
  const eyeNormal = unit(transformDirection(modelView, frame.normal))
  const toCamera = unit([-eyeCenter[0], -eyeCenter[1], -eyeCenter[2]])
  if (!eyeNormal || !toCamera) return null
  return { corners: [tl, tr, br, bl], facing: dot(eyeNormal, toCamera) }
}

/**
 * CSS `matrix3d` mapping an `size` x `size` box (transform-origin 0 0) onto the
 * quad `corners` (TL, TR, BR, BL). Solves the standard 8-unknown projective
 * system, so perspective foreshortening of the die is reproduced exactly.
 * Returns null for a degenerate (collapsed) quad.
 */
export function quadToMatrix3d(corners: [Vec2, Vec2, Vec2, Vec2], size: number): string | null {
  const src: Vec2[] = [[0, 0], [size, 0], [size, size], [0, size]]
  const rows: number[][] = []
  for (let i = 0; i < 4; i++) {
    const [x, y] = src[i]
    const [u, v] = corners[i]
    rows.push([x, y, 1, 0, 0, 0, -u * x, -u * y, u])
    rows.push([0, 0, 0, x, y, 1, -v * x, -v * y, v])
  }
  for (let col = 0; col < 8; col++) {
    let pivot = col
    for (let r = col + 1; r < 8; r++) if (Math.abs(rows[r][col]) > Math.abs(rows[pivot][col])) pivot = r
    if (Math.abs(rows[pivot][col]) < 1e-9) return null
    ;[rows[col], rows[pivot]] = [rows[pivot], rows[col]]
    for (let r = 0; r < 8; r++) {
      if (r === col) continue
      const factor = rows[r][col] / rows[col][col]
      for (let c = col; c < 9; c++) rows[r][c] -= factor * rows[col][c]
    }
  }
  const h = rows.map((row, i) => row[8] / row[i])
  const num = (n: number) => String(Number(n.toPrecision(9)))
  // Row-major H = [[h0 h1 h2], [h3 h4 h5], [h6 h7 1]] to column-major matrix3d.
  return `matrix3d(${[
    h[0], h[3], 0, h[6],
    h[1], h[4], 0, h[7],
    0, 0, 1, 0,
    h[2], h[5], 0, 1,
  ].map(num).join(',')})`
}

/** A source-cover crop window in source-UV coordinates (v grows upward). */
export interface FaceArtCrop {
  /** Source-rect left edge, in source UV units. */
  u: number
  /** Source-rect bottom edge, in source UV units. */
  v: number
  /** Source-rect width, in source UV units. */
  width: number
  /** Source-rect height, in source UV units. */
  height: number
}

/**
 * Orient a face frame's art basis so a broad flat top edge of the upright face
 * is the top (e.g. triangular d4 faces land apex-down after their atlas UV
 * turn, leaving the broad edge at -v). Both axes negate together to preserve
 * handedness, so the crop and the settle pose stay in one stable face-local
 * frame instead of rotating per frame.
 */
export function orientFaceArtFrame(frame: FaceFrame): FaceFrame {
  const top = frame.outline.reduce((max, point) => Math.max(max, point[1]), -Infinity)
  const topEdgeCount = frame.outline.reduce((count, point) => count + (point[1] === top ? 1 : 0), 0)
  if (topEdgeCount > 1) return frame
  if (top <= 0) return frame
  return {
    ...frame,
    axisU: negate(frame.axisU),
    axisV: negate(frame.axisV),
    outline: frame.outline.map(([u, v]) => [0 - u, 0 - v]),
  }
}

/**
 * Source-cover crop for one face: top-aligned to the face's broad top edge,
 * preserving the source aspect ratio (no stretching) and prioritizing the
 * upper quarter of the source (masthead/title) while still showing the rest of
 * the artwork that fits.
 */
export function getFaceArtCrop(frame: FaceFrame, sourceWidth: number, sourceHeight: number): FaceArtCrop {
  const oriented = orientFaceArtFrame(frame)
  const top = oriented.outline.reduce((max, point) => Math.max(max, point[1]), -Infinity)
  const bottom = oriented.outline.reduce((min, point) => Math.min(min, point[1]), Infinity)
  // Inset bounds of the actual polygon decide how much of the source this face can show.
  const inset = Math.min(1, Math.max(0, (top - bottom) / 2))
  const sourceAspect = sourceWidth > 0 && sourceHeight > 0 ? sourceWidth / sourceHeight : 1
  const windowHeight = sourceHeight * inset
  const width = Math.min(sourceWidth, windowHeight * sourceAspect)
  const height = Math.min(sourceHeight, windowHeight)
  // Top-aligned to the broad top edge, so the upper source quarter (title) leads.
  const topFraction = (1 + top) / 2
  const v = sourceHeight * (topFraction - inset)
  const u = sourceWidth - width > 1e-9 ? (sourceWidth - width) / 2 : 0
  return { u, v, width, height }
}

/**
 * Column-major 4x4 product `a * b` (element (row, col) lives at flat[row + 4 * col]).
 */
export function matMul(a: ArrayLike<number>, b: ArrayLike<number>): number[] {
  const out = new Array<number>(16).fill(0)
  for (let row = 0; row < 4; row += 1) {
    for (let col = 0; col < 4; col += 1) {
      let sum = 0
      for (let k = 0; k < 4; k += 1) sum += a[row + 4 * k] * b[k + 4 * col]
      out[row + 4 * col] = sum
    }
  }
  return out
}

function matrixTo3dString(matrix: number[]): string {
  const num = (n: number) => String(Number(n.toPrecision(9)))
  const flat: number[] = []
  for (let col = 0; col < 4; col += 1) {
    for (let row = 0; row < 4; row += 1) flat.push(matrix[row + 4 * col])
  }
  return `matrix3d(${flat.map(num).join(',')})`
}

/**
 * Direct plane projection (#6046 owner investigation): compute
 * `clipMatrix = projection * modelView` once per frame and derive the CSS
 * `matrix3d` from the face's local plane origin and its two fixed basis vectors,
 * composed with the requested source-cover crop. This is the mathematically
 * equivalent, cheaper replacement for the per-face 8-variable homography solve
 * and reproduces perspective foreshortening (including intermediate poses) exactly.
 */
export function planeMatrix(
  clipMatrix: ArrayLike<number>,
  frame: FaceFrame,
  boxWidth: number,
  boxHeight: number,
  crop: FaceArtCrop = { u: 0, v: 0, width: boxWidth, height: boxHeight },
  sourceWidth = boxWidth,
  sourceHeight = boxHeight,
): string | null {
  const { center, axisU, axisV, radius } = frame
  if (!(boxWidth > 0) || !(boxHeight > 0) || !(radius > 0) || !(sourceWidth > 0) || !(sourceHeight > 0)) return null
  const width = Math.min(Math.max(crop.width, 0), sourceWidth)
  const height = Math.min(Math.max(crop.height, 0), sourceHeight)
  const u = Math.min(Math.max(crop.u, 0), Math.max(0, sourceWidth - width))
  const v = Math.min(Math.max(crop.v, 0), Math.max(0, sourceHeight - height))
  const tMat: number[] = new Array<number>(16).fill(0)
  tMat[0] = 1
  tMat[5] = 1
  tMat[10] = 1
  tMat[15] = 1
  tMat[12] = center[0] - 2 * radius * axisU[0] + 2 * radius * axisV[0]
  tMat[13] = center[1] - 2 * radius * axisU[1] + 2 * radius * axisV[1]
  tMat[14] = center[2] - 2 * radius * axisU[2] + 2 * radius * axisV[2]
  const sMat: number[] = new Array<number>(16).fill(0)
  sMat[0] = axisU[0] * 4 * radius
  sMat[4] = axisU[1] * 4 * radius
  sMat[8] = axisU[2] * 4 * radius
  sMat[1] = -axisV[0] * 4 * radius
  sMat[5] = -axisV[1] * 4 * radius
  sMat[9] = -axisV[2] * 4 * radius
  sMat[15] = 1
  const sourceToPlane = matMul(matMul(clipMatrix, tMat), sMat)
  // Element box fraction eSx = x / boxWidth (left -> right), eSy = y / boxHeight (top -> bottom).
  const tMatSrc: number[] = new Array<number>(16).fill(0)
  const sMatSrc: number[] = new Array<number>(16).fill(0)
  tMatSrc[0] = 1
  tMatSrc[5] = 1
  tMatSrc[10] = 1
  tMatSrc[15] = 1
  tMatSrc[12] = u / sourceWidth
  tMatSrc[13] = sourceHeight - v - height
  tMatSrc[14] = sourceHeight - v - height
  sMatSrc[0] = width / (sourceWidth * boxWidth)
  sMatSrc[4] = width / (sourceWidth * boxWidth)
  sMatSrc[8] = width / (sourceWidth * boxWidth)
  sMatSrc[1] = height / (sourceHeight * boxHeight)
  sMatSrc[5] = height / (sourceHeight * boxHeight)
  sMatSrc[9] = height / (sourceHeight * boxHeight)
  sMatSrc[15] = 1
  const elementToSource = matMul(tMatSrc, sMatSrc)
  const m = matMul(sourceToPlane, elementToSource)
  return matrixTo3dString(m)
}
