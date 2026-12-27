import { expect, type Locator, type Page } from '@playwright/test'

/**
 * Real-renderer probe machinery for the #7364 spatial throw regression:
 * grid covers with landmark dots, an independent reference projection of the
 * physical mesh pose, and pixel containment of the rendered die inside the
 * stage rect. The spec composes these probes around its controlled-clock
 * throw steps.
 */

export const rootSelector = '[data-testid="dice-playground-canvas"] .dice-3d'

const CAMERA_Z = 4 // the playground uses the Dice3D default, not Roll hero framing

export interface PoseSample {
  at: number
  motion: string | null
  settledFace: string | null
  rotation: number[]
  position: number[]
  /** Tilt, distance and table point of the camera; straight above when absent. */
  view: number[]
  stage: Rect
  canvas: Rect
  artVisible: Array<{ face: number; rect: Rect }>
}

export interface Rect {
  x: number
  y: number
  width: number
  height: number
}

/** A projected point in viewport pixels. */
export interface ScreenPoint {
  x: number
  y: number
}

const D6_FACE_1 = {
  center: [0, 0, 0.9],
  normal: [0, 0, 1],
  u: [1, 0, 0],
  v: [0, 1, 0],
  left: -0.9,
  top: 0.9,
  width: 1.8,
  height: 1.8,
}
const MARKERS = [
  { x: 100, y: 95, color: '#ff0000' },
  { x: 300, y: 110, color: '#00ff00' },
  { x: 180, y: 300, color: '#0000ff' },
]
const INSET = 0.93

function rotate(p: number[], rotation: number[]): number[] {
  const [x, y, z] = rotation
  const a = Math.cos(x), b = Math.sin(x)
  const c = Math.cos(y), d = Math.sin(y)
  const e = Math.cos(z), f = Math.sin(z)
  const px = e * p[0] - f * p[1]
  const py = f * p[0] + e * p[1]
  const qx = c * px + d * p[2]
  const qz = -d * px + c * p[2]
  return [qx, a * py - b * qz, b * py + a * qz]
}

const TABLE_DEPTH = 8
const ABOVE = [0, 15, 0, 0]

/** A world point in the camera's own axes: right, up and distance ahead. */
function fromCamera([x, y, z]: number[], [tilt, distance, atX, atY]: number[]): number[] {
  const away = distance - ABOVE[1] + CAMERA_Z + TABLE_DEPTH
  const [sin, cos] = [Math.sin(tilt), Math.cos(tilt)]
  const [right, py, pz] = [x - atX, y - atY + away * sin, z + TABLE_DEPTH - away * cos]
  return [right, py * cos + pz * sin, py * sin - pz * cos]
}

function referencePoint(marker: { x: number; y: number }, pose: { rotation: number[]; position: number[]; view: number[]; rect: Rect }): ScreenPoint {
  // 400x600 portrait, CSS object-fit: cover, object-position: center top.
  const scale = Math.max(D6_FACE_1.width / 400, D6_FACE_1.height / 600)
  const u = D6_FACE_1.left + D6_FACE_1.width / 2 + (marker.x - 200) * scale
  const v = D6_FACE_1.top - marker.y * scale
  const local = D6_FACE_1.center.map((c, i) => c + INSET * (D6_FACE_1.u[i] * u + D6_FACE_1.v[i] * v))
  const [rx, ry, rz] = rotate(local, pose.rotation)
  const [x, y, ahead] = fromCamera([rx + pose.position[0], ry + pose.position[1], rz + pose.position[2]], pose.view)
  const focal = pose.rect.height / (2 * Math.tan(25 * Math.PI / 180))
  return {
    x: pose.rect.x + pose.rect.width / 2 + focal * x / ahead,
    y: pose.rect.y + pose.rect.height / 2 - focal * y / ahead,
  }
}

/** True when the d6 face-1 landmark grid is front-facing enough to probe. */
export function faceOneProbeable(rotation: number[], position: number[], view: number[]): boolean {
  const normal = rotate(D6_FACE_1.normal, rotation)
  const center = rotate(D6_FACE_1.center, rotation).map((value, i) => value + position[i])
  const eye = fromCamera(center, view)
  const tip = fromCamera(center.map((value, i) => value + normal[i]), view)
  const toward = [tip[0] - eye[0], tip[1] - eye[1], eye[2] - tip[2]]
  const reach = Math.hypot(...eye)
  // Close enough to face on, and near enough to measure the dots.
  return (toward[0] * -eye[0] + toward[1] * -eye[1] + toward[2] * eye[2]) / reach > 0.5
}

export function samplePose(page: Page, at: number): Promise<PoseSample> {
  return page.locator(rootSelector).evaluate((node, at) => {
    const parse = (attribute: string | null): number[] => {
      const values = (attribute ?? '').split(',').map(Number)
      return values.length === 3 && values.every(Number.isFinite) ? values : []
    }
    const rotation = parse(node.getAttribute('data-die-rotation'))
    const position = parse(node.getAttribute('data-die-position'))
    if (rotation.length !== 3 || position.length !== 3) throw new Error('Missing physical pose')
    const view = (node.getAttribute('data-die-view') ?? '0,15,0,0').split(',').map(Number)
    const stage = node.closest('[data-testid="dice-playground-canvas"]')
    const canvas = node.querySelector('canvas')
    if (!(stage instanceof HTMLElement) || !canvas) throw new Error('Missing stage or canvas')
    const artVisible = [...node.querySelectorAll<HTMLElement>('.dice-art-layer img')]
      .flatMap((image) => image.style.visibility === 'visible'
        ? [{
            face: Number(image.dataset.dieFace ?? -1),
            rect: image.getBoundingClientRect().toJSON(),
          }]
        : [])
    return {
      at,
      motion: node.getAttribute('data-motion'),
      settledFace: node.getAttribute('data-settled-face'),
      rotation,
      position,
      view,
      stage: stage.getBoundingClientRect().toJSON(),
      canvas: canvas.getBoundingClientRect().toJSON(),
      artVisible,
    }
  }, at)
}

export async function installGridCovers(root: Locator) {
  await root.locator('.dice-art-layer img').evaluateAll(async (nodes, markers) => {
    for (const node of nodes) {
      if (!(node instanceof HTMLImageElement)) throw new Error('Expected cover image')
      const dots = node.dataset.dieFace === '1' ? markers.map(({ x, y, color }: { x: number; y: number; color: string }) =>
        '<circle cx="' + x + '" cy="' + y + '" r="20" fill="' + color + '"/>',
      ).join('') : ''
      const svg = '<svg xmlns="http://www.w3.org/2000/svg" width="400" height="600">' +
        '<rect width="400" height="600" fill="#777777"/>' +
        '<path d="M0 200H400 M200 0V400" stroke="#333333" stroke-width="4"/>' + dots + '</svg>'
      node.src = 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(svg)
      await node.decode()
    }
  }, MARKERS)
}

export interface PixelProbe {
  observations: Array<{ at: number; rotation: number[]; result: unknown }>
  containment: Array<{ at: number; bounds: { minX: number; minY: number; maxX: number; maxY: number } | null }>
}

/**
 * Screenshot the presented composite, a GPU-only raster and an empty raster,
 * then verify the landmark dots sit on the independently projected physical
 * coordinates and the rendered die stays inside the stage rect.
 */
export async function probeRegistration(
  page: Page,
  root: Locator,
  at: number,
  pose: { rotation: number[]; position: number[]; view: number[]; rect: Rect },
) {
  const expected = MARKERS.map((marker) => referencePoint(marker, pose))
  const composite = await page.screenshot({ scale: 'css' })
  let geometry: Buffer
  let background: Buffer
  try {
    await root.evaluate((node) => {
      const art = node.querySelector<HTMLElement>('.dice-art-layer')
      if (!art) throw new Error('Missing art layer')
      art.style.opacity = '0'
    })
    geometry = await page.screenshot({ scale: 'css' })
    await root.evaluate((node) => {
      const canvas = node.querySelector('canvas')
      if (!canvas) throw new Error('Missing canvas')
      canvas.style.opacity = '0'
    })
    background = await page.screenshot({ scale: 'css' })
  } finally {
    await root.evaluate((node) => {
      node.querySelector<HTMLElement>('.dice-art-layer')?.style.removeProperty('opacity')
      node.querySelector('canvas')?.style.removeProperty('opacity')
    })
  }
  expect(await samplePose(page, at)).toMatchObject({ rotation: pose.rotation, position: pose.position })
  const measured = await page.evaluate(async ({ sources, expected, rect }) => {
    const pixels = await Promise.all(sources.map(async (source) => {
      const img = new Image()
      img.src = 'data:image/png;base64,' + source
      await img.decode()
      const canvas = document.createElement('canvas')
      canvas.width = img.naturalWidth
      canvas.height = img.naturalHeight
      const ctx = canvas.getContext('2d')
      if (!ctx) throw new Error('Cannot inspect screenshot pixels')
      ctx.drawImage(img, 0, 0)
      return ctx.getImageData(0, 0, canvas.width, canvas.height)
    }))
    const [compositeData, geometryData, backgroundData] = pixels
    const marks = expected.map((point, channel) => {
      let count = 0, sumX = 0, sumY = 0, onGeometry = 0
      for (let y = Math.max(0, Math.floor(rect.y)); y < Math.min(compositeData.height, Math.ceil(rect.y + rect.height)); y++) {
        for (let x = Math.max(0, Math.floor(rect.x)); x < Math.min(compositeData.width, Math.ceil(rect.x + rect.width)); x++) {
          const offset = (y * compositeData.width + x) * 4
          const rgb = [compositeData.data[offset], compositeData.data[offset + 1], compositeData.data[offset + 2]]
          if (rgb[channel] < 65 || rgb.some((value, i) => i !== channel && value > rgb[channel] / 3)) continue
          count++
          sumX += x + 0.5
          sumY += y + 0.5
          if ([0, 1, 2].some((i) => Math.abs(geometryData.data[offset + i] - backgroundData.data[offset + i]) > 8)) onGeometry++
        }
      }
      return {
        channel, count, onGeometry,
        errorPx: count > 0 ? Math.hypot(sumX / count - point.x, sumY / count - point.y) : null,
      }
    })
    // Containment: every rendered die pixel (geometry minus background) must
    // stay inside the stage rect, so the throw never clips or shifts chrome.
    let bounds: { minX: number; minY: number; maxX: number; maxY: number } | null = null
    for (let y = 0; y < Math.min(geometryData.height, backgroundData.height); y++) {
      for (let x = 0; x < Math.min(geometryData.width, backgroundData.width); x++) {
        const offset = (y * geometryData.width + x) * 4
        if (![0, 1, 2].some((i) => Math.abs(geometryData.data[offset + i] - backgroundData.data[offset + i]) > 8)) continue
        bounds = bounds === null
          ? { minX: x, minY: y, maxX: x, maxY: y }
          : {
            minX: Math.min(bounds.minX, x),
            minY: Math.min(bounds.minY, y),
            maxX: Math.max(bounds.maxX, x),
            maxY: Math.max(bounds.maxY, y),
          }
      }
    }
    return { marks, bounds }
  }, {
    sources: [composite, geometry, background].map((buffer) => buffer.toString('base64')),
    expected,
    rect: pose.rect,
  })
  return { marks: measured.marks, bounds: measured.bounds }
}

export function expectWithinStage(bounds: PixelProbe['containment'][number]['bounds'], stage: Rect) {
  expect(bounds, 'rendered die must produce geometry').not.toBeNull()
  if (bounds === null) return
  const tolerance = 2
  expect(bounds.minX).toBeGreaterThanOrEqual(stage.x - tolerance)
  expect(bounds.minY).toBeGreaterThanOrEqual(stage.y - tolerance)
  expect(bounds.maxX).toBeLessThanOrEqual(stage.x + stage.width + tolerance)
  expect(bounds.maxY).toBeLessThanOrEqual(stage.y + stage.height + tolerance)
}

/**
 * Bounding box of the rendered die: GPU raster with the DOM art layer hidden,
 * minus an empty raster at the same frozen pose. Every rendered pixel must
 * stay inside the stage rect, so the throw never clips or shifts the chrome.
 */
export async function probeSilhouetteBounds(page: Page, root: Locator) {
  let geometry: Buffer
  let background: Buffer
  try {
    await root.evaluate((node) => {
      const art = node.querySelector<HTMLElement>('.dice-art-layer')
      if (!art) throw new Error('Missing art layer')
      art.style.opacity = '0'
      const canvas = node.querySelector('canvas')
      if (!canvas) throw new Error('Missing canvas')
      canvas.style.opacity = '0'
    })
    background = await page.screenshot({ scale: 'css' })
    await root.evaluate((node) => {
      const canvas = node.querySelector('canvas')
      if (!canvas) throw new Error('Missing canvas')
      canvas.style.removeProperty('opacity')
    })
    geometry = await page.screenshot({ scale: 'css' })
  } finally {
    await root.evaluate((node) => {
      node.querySelector<HTMLElement>('.dice-art-layer')?.style.removeProperty('opacity')
      node.querySelector('canvas')?.style.removeProperty('opacity')
    })
  }
  return page.evaluate(async ({ sources }) => {
    const pixels = await Promise.all(sources.map(async (source) => {
      const img = new Image()
      img.src = 'data:image/png;base64,' + source
      await img.decode()
      const canvas = document.createElement('canvas')
      canvas.width = img.naturalWidth
      canvas.height = img.naturalHeight
      const ctx = canvas.getContext('2d')
      if (!ctx) throw new Error('Cannot inspect screenshot pixels')
      ctx.drawImage(img, 0, 0)
      return ctx.getImageData(0, 0, canvas.width, canvas.height)
    }))
    const [geometryData, backgroundData] = pixels
    let result: { minX: number; minY: number; maxX: number; maxY: number } | null = null
    for (let y = 0; y < Math.min(geometryData.height, backgroundData.height); y++) {
      for (let x = 0; x < Math.min(geometryData.width, backgroundData.width); x++) {
        const offset = (y * geometryData.width + x) * 4
        if (![0, 1, 2].some((i) => Math.abs(geometryData.data[offset + i] - backgroundData.data[offset + i]) > 8)) continue
        result = result === null
          ? { minX: x, minY: y, maxX: x, maxY: y }
          : {
            minX: Math.min(result.minX, x),
            minY: Math.min(result.minY, y),
            maxX: Math.max(result.maxX, x),
            maxY: Math.max(result.maxY, y),
          }
      }
    }
    return result
  }, { sources: [geometry, background].map((buffer) => buffer.toString('base64')) })
}

export const FRAME_MS = 16

/** Open the playground and wait until the die rests on a stable pose. */
export async function openPlayground(
  page: Page,
  options: { sides?: number; face?: number; fixture?: 'art' | 'actions'; stage?: 'fluid' },
) {
  const sides = options.sides ?? 6
  const face = options.face ?? 1
  const fixture = options.fixture ?? 'art'
  const stage = options.stage ?? 'fluid'
  await page.goto(`/dice-playground.html?fixture=${fixture}&sides=${sides}&face=${face}&pool=full&stage=${stage}`)
  const root = page.locator(rootSelector)
  await expect(root).toHaveAttribute('data-art-ready', 'true')
  await expect(root.locator('canvas')).toBeVisible()
  expect(await root.locator('canvas').evaluate((node) =>
    node instanceof HTMLCanvasElement && node.getContext('webgl2') !== null,
  ), 'the regression requires a real GPU canvas, not the fallback').toBe(true)
  // The initial value eases to its upright pose; wait for the renderer to
  // report rest AND hold a stable pose, so a throw never starts mid-ease.
  await expect(root).toHaveAttribute('data-motion', 'idle')
  await expect.poll(async () => {
    const first = (await samplePose(page, 0)).rotation.join(',')
    await page.waitForTimeout(120)
    const second = (await samplePose(page, 0)).rotation.join(',')
    return first === second ? first : ''
  }, { timeout: 10000 }).not.toBe('')
  return root
}

export async function clickByTestId(page: Page, testId: string) {
  // DOM click avoids Playwright's actionability RAF waiting on a paused clock.
  await page.getByTestId(testId).evaluate((node) => {
    if (!(node instanceof HTMLButtonElement)) throw new Error('Missing button ' + node.nodeName)
    node.click()
  })
}

/**
 * Run one authoritative throw under the controlled clock; sample every frame.
 * The optional probe runs between clock steps while the pose is frozen, so
 * screenshots register against the exact sampled frame instead of a stale one.
 */
export async function runThrow(
  page: Page,
  targetFace: number,
  probe?: (sample: PoseSample, phase: 'flight' | 'settled') => Promise<void>,
) {
  await clickByTestId(page, 'throw-die')
  const samples: PoseSample[] = []
  let settledIndex = -1
  for (let step = 1; step <= 220; step += 1) {
    await page.clock.runFor(FRAME_MS)
    const sample = await samplePose(page, step * FRAME_MS)
    samples.push(sample)
    const settled = sample.motion === 'settled' && sample.settledFace === String(targetFace)
    if (probe && !settled) await probe(sample, 'flight')
    if (settled) {
      settledIndex = samples.length - 1
      break
    }
  }
  expect(settledIndex, `throw to face ${targetFace} must settle within the envelope`).toBeGreaterThan(0)
  if (probe) await probe(samples[settledIndex], 'settled')
  return { samples, settledIndex }
}
