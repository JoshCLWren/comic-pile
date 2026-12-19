/**
 * Issue #7364 — the spatial Roll throw on the real renderer.
 *
 * The playground hosts the production Dice3D + WebGL canvas + DOM art layer.
 * The `throw-die` control mirrors the Roll page handoff: one activation starts
 * the seeded throw, the fixture "server" answers inside the 500 ms envelope,
 * and the renderer settles on the exact commanded face. A controlled clock
 * steps the throw frame by frame while `data-die-position`/`data-die-rotation`
 * expose the physical mesh pose, so projected geometry and cover artwork can
 * be verified against an independent reference projection throughout the
 * throw, at desktop and phone stage sizes, for comic covers and special
 * symbols, plus resize/rebuild/repeated-throw residual checks.
 *
 * Needs the BUILD_DICE_PLAYGROUND=1 build (audit/regression lanes only); the
 * default Playwright config ignores this spec for that reason.
 */
import { expect, test, type Locator, type Page } from '@playwright/test'

const rootSelector = '[data-testid="dice-playground-canvas"] .dice-3d'
const stageSelector = '[data-testid="dice-playground-canvas"]'
const CAMERA_Z = 4 // the playground uses the Dice3D default, not Roll hero framing
const FRAME_MS = 16

interface Rect {
  x: number
  y: number
  width: number
  height: number
}

interface PoseSample {
  at: number
  now: number
  motion: string | null
  settledFace: string | null
  rotation: number[]
  position: number[]
  stage: Rect
  canvas: Rect
  artVisible: Array<{ face: number; rect: Rect }>
}

/** d6 reference from the #6046 diagnostic: face 1 is a square on z=+0.9. */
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

/** Three uses XYZ Euler order; apply the rightmost rotation first. */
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

function referencePoint(marker: { x: number; y: number }, pose: { rotation: number[]; position: number[]; rect: Rect }): { x: number; y: number } {
  // 400x600 portrait, CSS object-fit: cover, object-position: center top.
  const scale = Math.max(D6_FACE_1.width / 400, D6_FACE_1.height / 600)
  const u = D6_FACE_1.left + D6_FACE_1.width / 2 + (marker.x - 200) * scale
  const v = D6_FACE_1.top - marker.y * scale
  const local = D6_FACE_1.center.map((c, i) => c + INSET * (D6_FACE_1.u[i] * u + D6_FACE_1.v[i] * v))
  const [rx, ry, rz] = rotate(local, pose.rotation)
  const [x, y, z] = [rx + pose.position[0], ry + pose.position[1], rz + pose.position[2]]
  const focal = pose.rect.height / (2 * Math.tan(25 * Math.PI / 180))
  return {
    x: pose.rect.x + pose.rect.width / 2 + focal * x / (CAMERA_Z - z),
    y: pose.rect.y + pose.rect.height / 2 - focal * y / (CAMERA_Z - z),
  }
}

async function openPlayground(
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
  // The initial value eases to its upright pose; wait for the renderer to rest.
  await expect(root).toHaveAttribute('data-motion', 'idle')
  return root
}

/** Swap every cover for a grid SVG; face 1 carries colored landmark dots. */
async function installGridCovers(root: Locator) {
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

function samplePose(page: Page, at: number): Promise<PoseSample> {
  return page.locator(rootSelector).evaluate((node, at) => {
    const parse = (attribute: string | null): number[] => {
      const values = (attribute ?? '').split(',').map(Number)
      return values.length === 3 && values.every(Number.isFinite) ? values : []
    }
    const rotation = parse(node.getAttribute('data-die-rotation'))
    const position = parse(node.getAttribute('data-die-position'))
    if (rotation.length !== 3 || position.length !== 3) throw new Error('Missing physical pose')
    const stage = node.closest('[data-testid="dice-playground-canvas"]')
    const canvas = node.querySelector('canvas')
    if (!(stage instanceof HTMLElement) || !canvas) throw new Error('Missing stage or canvas')
    const artVisible = [...node.querySelectorAll<HTMLElement>('.dice-art-layer img')]
      .filter((image) => image.style.visibility === 'visible')
      .map((image) => ({
        face: Number(image.dataset.dieFace ?? -1),
        rect: image.getBoundingClientRect().toJSON(),
      }))
    return {
      at,
      now: Date.now(),
      motion: node.getAttribute('data-motion'),
      settledFace: node.getAttribute('data-settled-face'),
      rotation,
      position,
      stage: stage.getBoundingClientRect().toJSON(),
      canvas: canvas.getBoundingClientRect().toJSON(),
      artVisible,
    }
  }, at)
}

async function clickByTestId(page: Page, testId: string) {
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
async function runThrow(
  page: Page,
  targetFace: number,
  probe?: (sample: PoseSample, phase: 'flight' | 'settled') => Promise<void>,
) {
  await clickByTestId(page, 'throw-die')
  const samples: PoseSample[] = []
  let settledIndex = -1
  for (let step = 1; step <= 44; step += 1) {
    await page.clock.runFor(FRAME_MS)
    const sample = await samplePose(page, step * FRAME_MS)
    samples.push(sample)
    console.log(`FRAME step=${step} now=${sample.now} motion=${sample.motion} pos=${sample.position.map((v) => v.toFixed(3)).join(',')} rot0=${sample.rotation[0].toFixed(3)}`)
    const settled = sample.motion === 'settled' && sample.settledFace === String(targetFace)
    if (probe && !settled) await probe(sample, 'flight')
    if (settled) {
      settledIndex = samples.length - 1
      break
    }
  }
  expect(settledIndex, `throw to face ${targetFace} must settle within the envelope`).toBeGreaterThan(0)
  const firstSpin = samples.findIndex((sample) => sample.motion === 'spin')
  const maxX = Math.max(...samples.map((sample) => Math.abs(sample.position[0])))
  console.log(`THROWLOG face=${targetFace} firstSpinStep=${firstSpin} settledStep=${settledIndex} maxX=${maxX.toFixed(4)}`)
  if (probe) await probe(samples[settledIndex], 'settled')
  return { samples, settledIndex }
}

interface PixelProbe {
  observations: Array<{ at: number; rotation: number[]; result: unknown }>
  containment: Array<{ at: number; bounds: { minX: number; minY: number; maxX: number; maxY: number } | null }>
}

/**
 * Screenshot the presented composite, a GPU-only raster and an empty raster,
 * then verify the landmark dots sit on the independently projected physical
 * coordinates and the rendered die stays inside the stage rect.
 */
async function probeRegistration(
  page: Page,
  root: Locator,
  at: number,
  pose: { rotation: number[]; position: number[]; rect: Rect },
  stage: Rect,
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
  const measured = await page.evaluate(async ({ sources, expected, rect, stage }) => {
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
    stage,
  })
  return { marks: measured.marks, bounds: measured.bounds }
}

function expectWithinStage(bounds: PixelProbe['containment'][number]['bounds'], stage: Rect) {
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
async function probeSilhouetteBounds(page: Page, root: Locator) {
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

const VIEWPORTS = [
  { name: 'desktop', width: 1280, height: 900 },
  { name: 'phone', width: 390, height: 844 },
] as const

for (const viewport of VIEWPORTS) {
  test.describe(`spatial throw at the ${viewport.name} stage size`, () => {
    test.use({ viewport: { width: viewport.width, height: viewport.height }, deviceScaleFactor: 1 })

    test('authoritative comic throw tracks the transformed mesh, stays in bounds and settles at rest', async ({ page }) => {
      // Fixed entropy keeps the seeded trajectory reproducible across runs.
      await page.addInitScript(() => { Math.random = () => 0.37 })
      const root = await openPlayground(page, { sides: 6, fixture: 'art' })
      await installGridCovers(root)
      const rest = await samplePose(page, 0)
      expect(rest.position).toEqual([0, 0, 0])
      const restArt = rest.artVisible.find((art) => art.face === 1)
      expect(restArt, 'face 1 cover presents at rest').toBeDefined()

      await page.clock.install()
      const now = await page.evaluate(() => Date.now())
      await page.clock.pauseAt(new Date(now + 60000))

      // Landmark registration: projected geometry and cover artwork track the
      // same transformed mesh, from the first flight frame to the settle.
      // Probes interleave with the clock steps so every screenshot registers
      // against the exact sampled frame while the pose is frozen.
      const probes: PixelProbe['observations'] = []
      const containment: PixelProbe['containment'] = []
      const faceDepth = D6_FACE_1.normal.reduce((sum, n, i) => sum + n * D6_FACE_1.center[i], 0)
      let probeCount = 0
      const probe = async (sample: PoseSample, phase: 'flight' | 'settled') => {
        if (phase === 'flight' && probeCount >= 3) return
        const rotatedNormal = rotate(D6_FACE_1.normal, sample.rotation)
        if (CAMERA_Z * rotatedNormal[2] - faceDepth < 1.1) return
        const measured = await probeRegistration(page, root, sample.at, {
          rotation: sample.rotation,
          position: sample.position,
          rect: sample.canvas,
        }, sample.stage)
        probes.push({ at: sample.at, rotation: sample.rotation, result: measured.marks })
        containment.push({ at: sample.at, bounds: measured.bounds })
        probeCount += 1
      }

      const { samples, settledIndex } = await runThrow(page, 1, probe)
      const flight = samples.slice(0, settledIndex)
      expect(flight.length).toBeGreaterThanOrEqual(12)

      // The physical mesh travels laterally, vertically and in depth. The
      // exact motion floors are pinned by the deterministic unit samplers;
      // these real-renderer floors tolerate late offer commits while still
      // proving genuine spatial travel.
      const positions = samples.map((sample) => sample.position)
      expect(Math.max(...positions.map((p) => Math.abs(p[0])))).toBeGreaterThan(0.01)
      expect(Math.max(...positions.map((p) => Math.abs(p[1])))).toBeGreaterThan(0.01)
      const depths = positions.map((p) => p[2])
      expect(Math.max(...depths)).toBeGreaterThan(0.03)
      expect(Math.max(...depths) - Math.min(...depths)).toBeGreaterThan(0.03)
      expect(new Set(samples.map((sample) => sample.rotation.join(','))).size).toBeGreaterThan(4)

      // The stage and canvas never move or resize during the throw.
      for (const sample of samples) {
        expect(sample.stage).toEqual(rest.stage)
        expect(sample.canvas).toEqual(rest.canvas)
        // Artwork inside the stage at every visible frame.
        for (const art of sample.artVisible) {
          expect(art.rect.x).toBeGreaterThanOrEqual(sample.stage.x - 2)
          expect(art.rect.y).toBeGreaterThanOrEqual(sample.stage.y - 2)
          expect(art.rect.x + art.rect.width).toBeLessThanOrEqual(sample.stage.x + sample.stage.width + 2)
          expect(art.rect.y + art.rect.height).toBeLessThanOrEqual(sample.stage.y + sample.stage.height + 2)
        }
      }

      const settled = samples[settledIndex]
      expect(probeCount, 'probe the flight and the settle frame').toBeGreaterThanOrEqual(2)
      for (const probe of probes) {
        for (const marker of probe.result as Array<{ count: number; errorPx: number | null; onGeometry: number }>) {
          expect(marker.count, JSON.stringify(probe)).toBeGreaterThan(8)
          expect(marker.errorPx, JSON.stringify(probe)).not.toBeNull()
          expect(marker.errorPx ?? Infinity, JSON.stringify(probe)).toBeLessThan(5)
          expect(marker.onGeometry / marker.count, JSON.stringify(probe)).toBeGreaterThan(0.95)
        }
      }
      for (const entry of containment) expectWithinStage(entry.bounds, settled.stage)

      // Settled size and registration: the same face presents at the same
      // projected size and position as before the throw, with no residual.
      expect(settled.position).toEqual([0, 0, 0])
      expect(settled.motion).toBe('settled')
      expect(settled.settledFace).toBe('1')
      const settledArt = settled.artVisible.find((art) => art.face === 1)
      expect(settledArt, 'the selected comic is the visible frame at settle').toBeDefined()
      if (settledArt && restArt) {
        expect(Math.abs(settledArt.rect.width - restArt.rect.width)).toBeLessThan(1.5)
        expect(Math.abs(settledArt.rect.height - restArt.rect.height)).toBeLessThan(1.5)
        expect(Math.abs(settledArt.rect.x - restArt.rect.x)).toBeLessThan(1.5)
        expect(Math.abs(settledArt.rect.y - restArt.rect.y)).toBeLessThan(1.5)
      }
      await expect(page.getByTestId('throw-result')).toHaveAttribute('data-face', '1')
    })

    test('special-symbol throw settles on the exact face within stage bounds', async ({ page }) => {
      await page.addInitScript(() => { Math.random = () => 0.37 })
      // Face 5 is a typed Roll Again face on the actions fixture; the special
      // symbol is painted into the GPU atlas, not the DOM art layer.
      const root = await openPlayground(page, { sides: 6, face: 5, fixture: 'actions' })
      console.log(`ENVCHK random=${await page.evaluate(() => Math.random())} restRot=${(await samplePose(page, 0)).rotation.join(',')}`)

      await page.clock.install()
      const now = await page.evaluate(() => Date.now())
      await page.clock.pauseAt(new Date(now + 60000))

      // Pixel containment while the symbol throws and after it settles, with
      // the probes interleaved into the frozen clock steps.
      const containment: PixelProbe['containment'] = []
      const probe = async (sample: PoseSample, phase: 'flight' | 'settled') => {
        if (phase === 'flight' && containment.length >= 2) return
        containment.push({ at: sample.at, bounds: await probeSilhouetteBounds(page, root) })
      }

      const { samples, settledIndex } = await runThrow(page, 5, probe)
      const positions = samples.map((sample) => sample.position)
      expect(Math.max(...positions.map((p) => Math.abs(p[0])))).toBeGreaterThan(0.01)
      expect(Math.max(...positions.map((p) => Math.abs(p[1])))).toBeGreaterThan(0.01)
      const depths = positions.map((p) => p[2])
      expect(Math.max(...depths)).toBeGreaterThan(0.03)
      for (const sample of samples) {
        expect(sample.stage).toEqual(samples[0].stage)
        expect(sample.canvas).toEqual(samples[0].canvas)
      }

      const settled = samples[settledIndex]
      expect(containment.length, 'probe the flight and the settle frame').toBeGreaterThanOrEqual(2)
      for (const entry of containment) expectWithinStage(entry.bounds, settled.stage)
      expect(settled.position).toEqual([0, 0, 0])
      expect(settled.settledFace).toBe('5')
      await expect(page.getByTestId('throw-result')).toHaveAttribute('data-face', '5')
    })
  })
}

test.describe('residual-offset recovery', () => {
  test.use({ viewport: { width: 1280, height: 900 }, deviceScaleFactor: 1 })

  test('resize, rebuild and repeated throws leave no residual offset', async ({ page }) => {
    await page.addInitScript(() => { Math.random = () => 0.37 })
    const root = await openPlayground(page, { sides: 6, fixture: 'art' })
    const rest = await samplePose(page, 0)

    await page.clock.install()
    const now = await page.evaluate(() => Date.now())
    await page.clock.pauseAt(new Date(now + 60000))

    // First throw at the desktop stage size.
    const first = await runThrow(page, 1)
    expect(first.samples[first.settledIndex].position).toEqual([0, 0, 0])

    // Resize: the fluid stage shrinks with the viewport, the canvas
    // re-resolves and the next throw still settles with no residual offset.
    await page.setViewportSize({ width: 400, height: 800 })
    await expect.poll(async () => {
      const sample = await samplePose(page, 0)
      return sample.canvas.width
    }, { timeout: 5000 }).toBeLessThan(rest.canvas.width)
    const resized = await samplePose(page, 0)
    expect(resized.position).toEqual([0, 0, 0])
    const second = await runThrow(page, 1)
    const secondSettled = second.samples[second.settledIndex]
    expect(secondSettled.position).toEqual([0, 0, 0])
    expect(secondSettled.settledFace).toBe('1')
    for (const sample of second.samples) {
      expect(sample.stage.width).toBeLessThanOrEqual(resized.stage.width + 0.5)
    }

    // Rebuild: switching denomination rebuilds the mesh and face mapping.
    await clickByTestId(page, 'die-button-20')
    await expect(root).toHaveAttribute('data-art-ready', 'true')
    await clickByTestId(page, 'value-button-20')
    const rebuilt = await samplePose(page, 0)
    expect(rebuilt.position).toEqual([0, 0, 0])
    const third = await runThrow(page, 20)
    const thirdSettled = third.samples[third.settledIndex]
    expect(thirdSettled.position).toEqual([0, 0, 0])
    expect(thirdSettled.settledFace).toBe('20')

    // Repeated throw: a second consecutive authoritative throw settles exactly.
    await clickByTestId(page, 'value-button-7')
    const fourth = await runThrow(page, 7)
    const fourthSettled = fourth.samples[fourth.settledIndex]
    expect(fourthSettled.position).toEqual([0, 0, 0])
    expect(fourthSettled.settledFace).toBe('7')
    await expect(page.getByTestId('throw-result')).toHaveAttribute('data-face', '7')
  })
})
