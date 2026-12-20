import { expect, type Locator, type Page } from '@playwright/test'

type Rgb = [number, number, number]

interface Rect {
  left: number
  top: number
  right: number
  bottom: number
  width: number
  height: number
}

export interface CanvasProjection {
  /** Canvas CSS box (the renderer viewport). */
  frame: { width: number; height: number }
  background: Rgb
  corners: Rgb[]
  /** Share of sampled pixels painted by the solid. */
  paintedRatio: number
  /** Painted solid bounds in CSS pixels relative to the canvas. */
  bounds: Rect
  /** Painted extent as a share of each canvas dimension. */
  extentX: number
  extentY: number
  /** Painted extent against the limiting canvas dimension. */
  extent: number
  /** TEMPORARY (STEER-36 diagnostic): die-only region next to the painted rule. */
  diag: ProjectionDiagnostic
}

/** TEMPORARY (STEER-36 diagnostic): splits the painted pixels into the die and the rest. */
export interface ProjectionDiagnostic {
  /** Connected painted region that holds the painted pixel nearest the canvas centre. */
  dieBounds: Rect
  dieExtent: number
  diePixels: number
  outsidePixels: number
  edgeTouch: { left: number; top: number; right: number; bottom: number }
}

export interface EnvelopeSummary {
  /** Smallest projected extent across the sampled rotation frames. */
  faceMin: number
  /** Largest projected extent across the sampled rotation frames. */
  faceMax: number
  /** Painted extent of the rotation envelope against the limiting canvas dimension. */
  envelope: number
  /** Per-frame envelope values, in sample order. */
  samples: number[]
  frame: { width: number; height: number }
  /** Whether any sampled frame touches a canvas edge (clipping). */
  clipped: boolean
  /** Smallest distance from the painted solid to a canvas edge, in CSS px. */
  edgeMargin: number
}

/**
 * Sample the composited die canvas. The page background is opaque, so a
 * rectangular halo shows up as four corner pixels darker than the page; a
 * transparent stage keeps every corner at the page background while the centre
 * still paints the projected solid.
 *
 * Besides the corner/halo check this returns the painted solid's bounding box,
 * which is the only way to know how much of the stage the *real projected
 * object* (not its transparent canvas) occupies (issue #6045, A6).
 */
async function readCanvasProjection(
  page: Page,
  canvas: Locator,
): Promise<CanvasProjection> {
  const box = await canvas.boundingBox()
  const pngBase64 = (await canvas.screenshot()).toString('base64')
  const measured = await page.evaluate(async (base64): Promise<{
    background: Rgb
    corners: Rgb[]
    paintedRatio: number
    minX: number
    minY: number
    maxX: number
    maxY: number
    imageWidth: number
    imageHeight: number
    die: { minX: number; minY: number; maxX: number; maxY: number; pixels: number; outside: number }
    edgeTouch: { left: number; top: number; right: number; bottom: number }
  }> => {
    const image = new Image()
    image.src = `data:image/png;base64,${base64}`
    await image.decode()
    const surface = document.createElement('canvas')
    surface.width = image.naturalWidth
    surface.height = image.naturalHeight
    const context = surface.getContext('2d')
    if (!context) throw new Error('Unable to decode the die canvas pixels')
    context.drawImage(image, 0, 0)
    const data = context.getImageData(0, 0, surface.width, surface.height).data
    const background = parseBackgroundColor(getComputedStyle(document.body).backgroundColor)
    const pixel = (x: number, y: number): Rgb => {
      const index = (y * surface.width + x) * 4
      return [data[index], data[index + 1], data[index + 2]]
    }
    const corners: Rgb[] = [
      pixel(0, 0),
      pixel(surface.width - 1, 0),
      pixel(0, surface.height - 1),
      pixel(surface.width - 1, surface.height - 1),
    ]
    let sampled = 0
    let painted = 0
    let minX = surface.width
    let minY = surface.height
    let maxX = -1
    let maxY = -1
    const gridWidth = Math.ceil(surface.width / 2)
    const gridHeight = Math.ceil(surface.height / 2)
    const grid = new Uint8Array(gridWidth * gridHeight)
    for (let y = 0; y < surface.height; y += 2) {
      for (let x = 0; x < surface.width; x += 2) {
        sampled += 1
        const color = pixel(x, y)
        const differs = color.some(
          (value, channel) => Math.abs(value - background[channel]) > 24,
        )
        if (!differs) continue
        grid[(y / 2) * gridWidth + x / 2] = 1
        painted += 1
        if (x < minX) minX = x
        if (x > maxX) maxX = x
        if (y < minY) minY = y
        if (y > maxY) maxY = y
      }
    }
    const regionOf = () => {
      const centreX = gridWidth / 2
      const centreY = gridHeight / 2
      let seed = -1
      let best = Infinity
      for (let index = 0; index < grid.length; index += 1) {
        if (!grid[index]) continue
        const distance = ((index % gridWidth) - centreX) ** 2 + (Math.floor(index / gridWidth) - centreY) ** 2
        if (distance < best) {
          best = distance
          seed = index
        }
      }
      const region = { minX: -1, minY: -1, maxX: -2, maxY: -2, pixels: 0 }
      if (seed < 0) return region
      const seen = new Uint8Array(grid.length)
      const stack = [seed]
      seen[seed] = 1
      region.minX = gridWidth
      region.minY = gridHeight
      region.maxX = -1
      region.maxY = -1
      while (stack.length > 0) {
        const index = stack.pop()
        if (index === undefined) break
        const gx = index % gridWidth
        const gy = Math.floor(index / gridWidth)
        region.pixels += 1
        region.minX = Math.min(region.minX, gx * 2)
        region.minY = Math.min(region.minY, gy * 2)
        region.maxX = Math.max(region.maxX, gx * 2)
        region.maxY = Math.max(region.maxY, gy * 2)
        for (const [nx, ny] of [[gx - 1, gy], [gx + 1, gy], [gx, gy - 1], [gx, gy + 1]]) {
          if (nx < 0 || ny < 0 || nx >= gridWidth || ny >= gridHeight) continue
          const next = ny * gridWidth + nx
          if (!grid[next] || seen[next]) continue
          seen[next] = 1
          stack.push(next)
        }
      }
      return region
    }
    const region = regionOf()
    let edgeLeft = 0
    let edgeRight = 0
    let edgeTop = 0
    let edgeBottom = 0
    for (let gy = 0; gy < gridHeight; gy += 1) {
      edgeLeft += grid[gy * gridWidth]
      edgeRight += grid[gy * gridWidth + gridWidth - 1]
    }
    for (let gx = 0; gx < gridWidth; gx += 1) {
      edgeTop += grid[gx]
      edgeBottom += grid[(gridHeight - 1) * gridWidth + gx]
    }
    return {
      die: { ...region, outside: painted - region.pixels },
      edgeTouch: { left: edgeLeft, top: edgeTop, right: edgeRight, bottom: edgeBottom },
      background,
      corners,
      paintedRatio: painted / sampled,
      minX,
      minY,
      maxX,
      maxY,
      imageWidth: surface.width,
      imageHeight: surface.height,
    }

    // Local helper: the page body background is the composited canvas
    // background because the stage/canvas are transparent.
    function parseBackgroundColor(color: string): Rgb {
      const match = /rgba?\((\d+),\s*(\d+),\s*(\d+)/.exec(color)
      return match
        ? [Number(match[1]), Number(match[2]), Number(match[3])]
        : [20, 23, 29]
    }
  }, pngBase64)

  const frameWidth = box?.width ?? measured.imageWidth
  const frameHeight = box?.height ?? measured.imageHeight
  const scaleX = measured.imageWidth > 0 ? frameWidth / measured.imageWidth : 1
  const scaleY = measured.imageHeight > 0 ? frameHeight / measured.imageHeight : 1
  const empty = measured.maxX < measured.minX || measured.maxY < measured.minY
  const left = empty ? 0 : measured.minX * scaleX
  const top = empty ? 0 : measured.minY * scaleY
  const right = empty ? 0 : (measured.maxX + 1) * scaleX
  const bottom = empty ? 0 : (measured.maxY + 1) * scaleY
  const width = empty ? 0 : right - left
  const height = empty ? 0 : bottom - top
  const extentX = frameWidth > 0 ? width / frameWidth : 0
  const extentY = frameHeight > 0 ? height / frameHeight : 0
  const dieEmpty = measured.die.maxX < measured.die.minX
  const dieBounds: Rect = dieEmpty
    ? { left: 0, top: 0, right: 0, bottom: 0, width: 0, height: 0 }
    : {
        left: measured.die.minX * scaleX,
        top: measured.die.minY * scaleY,
        right: (measured.die.maxX + 1) * scaleX,
        bottom: (measured.die.maxY + 1) * scaleY,
        width: (measured.die.maxX + 1 - measured.die.minX) * scaleX,
        height: (measured.die.maxY + 1 - measured.die.minY) * scaleY,
      }
  const diag: ProjectionDiagnostic = {
    dieBounds,
    dieExtent: Math.max(
      frameWidth > 0 ? dieBounds.width / frameWidth : 0,
      frameHeight > 0 ? dieBounds.height / frameHeight : 0,
    ),
    diePixels: measured.die.pixels,
    outsidePixels: measured.die.outside,
    edgeTouch: measured.edgeTouch,
  }
  return {
    diag,
    frame: { width: frameWidth, height: frameHeight },
    background: measured.background,
    corners: measured.corners,
    paintedRatio: measured.paintedRatio,
    bounds: { left, top, right, bottom, width, height },
    extentX,
    extentY,
    extent: Math.max(extentX, extentY),
  }
}

/**
 * Sample the projected solid across real animation frames. Idle mode rotates a
 * full turn roughly every second, so the caller controls how much of the
 * rotation envelope to cover.
 */
export async function projectionSamples(
  page: Page,
  options: { frames?: number; intervalMs?: number } = {},
): Promise<CanvasProjection[]> {
  const { frames = 5, intervalMs = 0 } = options
  const canvas = page.locator('#main-die-3d canvas')
  await expect(canvas).toBeVisible()
  const samples: CanvasProjection[] = []
  for (let frame = 0; frame < frames; frame += 1) {
    if (frame > 0 && intervalMs > 0) await page.waitForTimeout(intervalMs)
    await page.evaluate(
      () => new Promise<void>((resolve) => requestAnimationFrame(() => resolve())),
    )
    samples.push(await readCanvasProjection(page, canvas))
  }
  return samples
}

/** Backwards-compatible silhouette sampling used by the halo regression test. */
export function silhouetteSamples(page: Page): Promise<CanvasProjection[]> {
  return projectionSamples(page, { frames: 5 })
}

export function expectSilhouetteOnly(samples: CanvasProjection[]): void {
  for (const sample of samples) {
    for (const corner of sample.corners) {
      for (let channel = 0; channel < 3; channel += 1) {
        expect(Math.abs(corner[channel] - sample.background[channel])).toBeLessThanOrEqual(24)
      }
    }
    expect(sample.paintedRatio).toBeGreaterThan(0.08)
  }
}

/**
 * Reduce sampled frames to the measurable rotation envelope. The envelope is
 * the largest projected extent; `faceMin` is the most face-on frame in the
 * same sample. Clipping is reported independently of the target so a solid
 * that is "big enough" by leaking past the canvas still fails.
 */
export function summarizeEnvelope(samples: CanvasProjection[]): EnvelopeSummary {
  expect(samples.length).toBeGreaterThan(0)
  const first = samples[0]
  const extents = samples.map((sample) => sample.extent)
  const frame = first.frame
  const edgeMargin = Math.min(
    ...samples.flatMap((sample) => [
      sample.bounds.left,
      sample.bounds.top,
      sample.frame.width - sample.bounds.right,
      sample.frame.height - sample.bounds.bottom,
    ]),
  )
  return {
    faceMin: Math.min(...extents),
    faceMax: Math.max(...extents),
    envelope: Math.max(...extents),
    samples: extents,
    frame,
    clipped: samples.some(
      (sample) =>
        sample.bounds.left <= 0 ||
        sample.bounds.top <= 0 ||
        sample.bounds.right >= sample.frame.width ||
        sample.bounds.bottom >= sample.frame.height,
    ),
    edgeMargin,
  }
}

/**
 * Acceptance target for the hero solid (issue #6045): the projected object,
 * including its rotation envelope, should occupy ~75–90% of the limiting
 * usable stage dimension. The die canvas is the renderer viewport, so its
 * limiting dimension is the measured stage. Deviations are reported in the
 * failure message instead of collapsing into a bare boolean.
 */
export function expectProjectedEnvelope(summary: EnvelopeSummary): void {
  expect(summary.clipped, 'projected solid must stay inside its canvas').toBe(false)
  expect(summary.edgeMargin, 'projected solid must keep a visible edge margin').toBeGreaterThan(0)
  expect(
    summary.envelope,
    `rotation envelope ${summary.envelope.toFixed(3)} of the ${summary.frame.width.toFixed(0)}×${summary.frame.height.toFixed(0)} canvas is outside the 0.75–0.90 target (deviation ${deviation(summary.envelope).toFixed(3)})`,
  ).toBeGreaterThanOrEqual(0.75)
  expect(
    summary.envelope,
    `rotation envelope ${summary.envelope.toFixed(3)} of the ${summary.frame.width.toFixed(0)}×${summary.frame.height.toFixed(0)} canvas is outside the 0.75–0.90 target (deviation ${deviation(summary.envelope).toFixed(3)})`,
  ).toBeLessThanOrEqual(0.9)
}

export function deviation(ratio: number): number {
  if (ratio < 0.75) return ratio - 0.75
  if (ratio > 0.9) return ratio - 0.9
  return 0
}
