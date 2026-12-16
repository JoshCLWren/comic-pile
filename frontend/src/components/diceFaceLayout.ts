import type { MeshFace, Vec2 } from './diceArtProjection'
import { getDiceSpecialFaceSymbol, SYMBOL_STROKE, type DiceSpecialFaceKind, type DiceSymbolBox } from './diceSpecialFaces'
import type { DiceRenderGlobalConfig } from './diceTypes'

/**
 * A face samples only the UVs of its non-degenerate triangles. Work in atlas
 * pixels so rectangular grids and the texture's vertical flip are explicit.
 * The hull has positive winding in UV space, negative in canvas space.
 */
function footprint(face: MeshFace, width: number, height: number) {
  const vertices = face.uvOutline.map(([u, v]): Vec2 => [u * width, (1 - v) * height])
  const cx = vertices.reduce((sum, p) => sum + p[0], 0) / vertices.length
  const cy = vertices.reduce((sum, p) => sum + p[1], 0) / vertices.length
  const edges = vertices.map(([x, y], i) => {
    const [x2, y2] = vertices[(i + 1) % vertices.length]
    const length = Math.hypot(x2 - x, y2 - y)
    const nx = (y2 - y) / length
    const ny = (x - x2) / length
    return { nx, ny, distance: nx * (cx - x) + ny * (cy - y) }
  })
  return { cx, cy, edges }
}

/** Each edge limits the scale of the most distant point, including round caps. */
export function fitSymbol(face: MeshFace, kind: DiceSpecialFaceKind, width: number, height: number): DiceSymbolBox {
  const { cx, cy, edges } = footprint(face, width, height)
  const points = getDiceSpecialFaceSymbol(kind).flatMap(path => path.points)
  const sign = face.turned ? -1 : 1
  let size = Infinity
  for (const { nx, ny, distance } of edges) {
    const reach = Math.max(...points.map(([x, y]) => sign * (nx * (0.5 - x) + ny * (0.5 - y))))
    // Keep 10% of the local clearance for the seam, plus a half-pixel
    // allowance for the painter's minimum one-pixel stroke.
    size = Math.min(size, (distance * 0.9 - 0.5) / (reach + SYMBOL_STROKE / 2))
  }
  return { x: cx - size / 2, y: cy - size / 2, size, turned: face.turned }
}

/** Centre measured ink and constrain any configured offset to the same polygon. */
export function paintFaceText(
  ctx: CanvasRenderingContext2D, face: MeshFace, text: string, requested: number,
  config: DiceRenderGlobalConfig, width: number, height: number,
): void {
  const { cx, cy, edges } = footprint(face, width, height)
  const font = (size: number) => `${config.fontWeight} ${size}px ${config.fontFamily}`
  ctx.textAlign = 'center'
  ctx.textBaseline = 'middle'
  ctx.font = font(requested)
  const metrics = ctx.measureText?.(text)
  const left = metrics?.actualBoundingBoxLeft ?? requested * text.length * 0.33
  const right = metrics?.actualBoundingBoxRight ?? left
  const top = metrics?.actualBoundingBoxAscent ?? requested * 0.45
  const bottom = metrics?.actualBoundingBoxDescent ?? top
  const dx = config.textOffsetX * config.tileSize
  const dy = config.textOffsetY * config.tileSize
  let scale = 1
  let shift = 1
  for (const { nx, ny, distance } of edges) {
    const reach = (Math.abs(nx) * (left + right) + Math.abs(ny) * (top + bottom)) / 2
    if (reach > 0) scale = Math.min(scale, distance * 0.88 / reach)
    const offset = -(nx * dx + ny * dy)
    if (offset > 0) shift = Math.min(shift, Math.max(0, distance * 0.9 - reach) / offset)
  }
  ctx.font = font(requested * scale)
  const x = cx + shift * dx
  const y = cy + shift * dy
  const correctionX = (left - right) * scale / 2
  const correctionY = (top - bottom) * scale / 2
  if (face.turned && typeof ctx.save === "function") {
    ctx.save()
    ctx.translate(x, y)
    ctx.rotate(Math.PI)
    ctx.fillText(text, correctionX, correctionY)
    ctx.restore()
  } else {
    ctx.fillText(text, x + correctionX, y + correctionY)
  }
}
