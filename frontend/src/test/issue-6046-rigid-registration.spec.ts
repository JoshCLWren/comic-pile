import { expect, test, type Page } from '@playwright/test'

// Diagnostic for #6046, using the actual Dice3D + WebGL canvas in the existing
// playground. No application routes, renderer hooks, or reader data are changed.
// Controlled-clock screenshots isolate spatial registration from live compositor
// timing. A separate live capture preserves frames for the timing investigation.
test.use({ viewport: { width: 1200, height: 900 }, deviceScaleFactor: 1 })

const markers = [
  { x: 100, y: 95, color: '#ff0000' },
  { x: 300, y: 110, color: '#00ff00' },
  { x: 180, y: 300, color: '#0000ff' },
]
// Place the additional fixtures inside the shared visible region of
// triangles, coin, kite and pentagon. Keep the original wide d6 baseline.
const insetMarkers = [
  { x: 158, y: 123, color: '#ff0000' },
  { x: 233, y: 138, color: '#00ff00' },
  { x: 198, y: 211, color: '#0000ff' },
]
const rootSelector = '[data-testid="dice-playground-canvas"] .dice-3d'
const cameraZ = 4 // playground uses the Dice3D default, not Roll hero framing
// Face 1 mesh-space references, independent of the rendering/projection
// code at run time. Signed normals follow the indexed triangle winding,
// not the center vector (notably d4 and d12). Box bounds are pre-inset.
const solids = [
  { sides: 2, center: [0, 0, 0.15], normal: [0, 0, 1], u: [1, 0, 0], v: [0, 1, 0],
    left: -0.86, top: 0.86, width: 1.72, height: 1.72 },
  { sides: 4, center: [0.19245, 0.19245, -0.19245], normal: [-0.57735, -0.57735, 0.57735],
    u: [-0.707107, 0.707107, 0], v: [-0.408248, -0.408248, -0.816497],
    left: -0.816497, top: 0.471405, width: 1.632993, height: 1.414214 },
  { sides: 6, center: [0, 0, 0.9], normal: [0, 0, 1], u: [1, 0, 0], v: [0, 1, 0],
    left: -0.9, top: 0.9, width: 1.8, height: 1.8 },
  { sides: 8, center: [1 / 3, 1 / 3, 1 / 3], normal: [0.57735, 0.57735, 0.57735],
    u: [-0.707107, 0, 0.707107], v: [0.408248, -0.816497, 0.408248],
    left: -0.707107, top: 0.408248, width: 1.414214, height: 1.224745 },
  { sides: 10, center: [0.487842, 0.331525, 0.354438], normal: [0.598519, 0.672815, 0.43485],
    u: [-0.801108, 0.50267, 0.324882], v: [0, -0.54281, 0.839856],
    left: -0.63931, top: 0.62403, width: 1.24827, height: 1.28162 },
  { sides: 12, center: [0, 0.675973, 0.417775], normal: [0, -0.850651, -0.525731],
    u: [-0.309017, -0.5, 0.809017], v: [-0.951056, 0.16246, -0.262866],
    left: -0.57735, top: 0.491123, width: 1.154701, height: 1.098185 },
  { sides: 20, center: [-0.458794, 0.458794, 0.458794], normal: [-0.57735, 0.57735, 0.57735],
    u: [-0.809017, -0.5, -0.309017], v: [0.110264, -0.645497, 0.755761],
    left: -0.525731, top: 0.303531, width: 1.051462, height: 0.910593 },
]
type Solid = typeof solids[number]
const inset = 0.93

interface Pose {
  rotation: number[]
  position: number[]
  rect: { x: number; y: number; width: number; height: number }
}

function rotate(p: number[], rotation: number[]): number[] {
  const [x, y, z] = rotation
  // Three uses XYZ Euler order; apply the rightmost rotation first.
  const a = Math.cos(x), b = Math.sin(x)
  const c = Math.cos(y), d = Math.sin(y)
  const e = Math.cos(z), f = Math.sin(z)
  const px = e * p[0] - f * p[1]
  const py = f * p[0] + e * p[1]
  const qx = c * px + d * p[2]
  const qz = -d * px + c * p[2]
  return [qx, a * py - b * qz, b * py + a * qz]
}

function referencePoint(marker: typeof markers[number], pose: Pose, solid: Solid) {
  // 400x600 portrait, CSS object-fit: cover, object-position: center top.
  const scale = Math.max(solid.width / 400, solid.height / 600)
  const u = solid.left + solid.width / 2 + (marker.x - 200) * scale
  const v = solid.top - marker.y * scale
  const local = solid.center.map((c, i) => c + inset * (solid.u[i] * u + solid.v[i] * v))
  const [rx, ry, rz] = rotate(local, pose.rotation)
  const [x, y, z] = [rx + pose.position[0], ry + pose.position[1], rz + pose.position[2]]
  const focal = pose.rect.height / (2 * Math.tan(25 * Math.PI / 180))
  return {
    x: pose.rect.x + pose.rect.width / 2 + focal * x / (cameraZ - z),
    y: pose.rect.y + pose.rect.height / 2 - focal * y / (cameraZ - z),
  }
}

async function installGridCovers(page: Page, sides = 6) {
  await page.goto('/dice-playground.html?fixture=art&sides=' + sides + '&face=1&pool=full&stage=large')
  const root = page.locator(rootSelector)
  await expect(root).toHaveAttribute('data-art-ready', 'true')
  await expect(root.locator('canvas')).toBeVisible()
  expect(await root.locator('canvas').evaluate((node) =>
    node instanceof HTMLCanvasElement && node.getContext('webgl2') !== null,
  ), 'the diagnostic requires a real GPU canvas, not the fallback').toBe(true)
  await expect(root).toHaveAttribute('data-motion', 'idle')
  await root.locator('.dice-art-layer img').evaluateAll(async (nodes, points) => {
    for (const node of nodes) {
      if (!(node instanceof HTMLImageElement)) throw new Error('Expected cover image')
      const dots = node.dataset.dieFace === '1' ? points.map(({ x, y, color }) =>
        '<circle cx="' + x + '" cy="' + y + '" r="20" fill="' + color + '"/>',
      ).join('') : ''
      const svg = '<svg xmlns="http://www.w3.org/2000/svg" width="400" height="600">' +
        '<rect width="400" height="600" fill="#777777"/>' +
        '<path d="M0 200H400 M200 0V400" stroke="#333333" stroke-width="4"/>' + dots + '</svg>'
      node.src = 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(svg)
      await node.decode()
    }
  }, sides === 6 ? markers : insetMarkers)
  return root
}

async function poseAt(page: Page): Promise<Pose> {
  return page.locator(rootSelector).evaluate((node) => {
    const canvas = node.querySelector('canvas')
    const rotation = node.getAttribute('data-die-rotation')?.split(',').map(Number)
    const rawPosition = node.getAttribute('data-die-position')?.split(',').map(Number)
    const position = rawPosition && rawPosition.length === 3 && rawPosition.every(Number.isFinite)
      ? rawPosition : [0, 0, 0]
    if (!canvas || !rotation || rotation.length !== 3 || !rotation.every(Number.isFinite)) {
      throw new Error('Missing physical pose')
    }
    const { x, y, width, height } = canvas.getBoundingClientRect()
    return { rotation, position, rect: { x, y, width, height } }
  })
}

async function inspectPixels(page: Page, screenshots: Buffer[], pose: Pose, solid: Solid) {
  const expected = (solid.sides === 6 ? markers : insetMarkers).map((marker) => referencePoint(marker, pose, solid))
  return page.evaluate(async ({ sources, expected, rect }) => {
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
    const [composite, geometry, background] = pixels
    return expected.map((point, channel) => {
      let count = 0, sumX = 0, sumY = 0, onGeometry = 0
      for (let y = Math.max(0, Math.floor(rect.y)); y < Math.min(composite.height, Math.ceil(rect.y + rect.height)); y++) {
        for (let x = Math.max(0, Math.floor(rect.x)); x < Math.min(composite.width, Math.ceil(rect.x + rect.width)); x++) {
          const offset = (y * composite.width + x) * 4
          const rgb = [composite.data[offset], composite.data[offset + 1], composite.data[offset + 2]]
          if (rgb[channel] < 65 || rgb.some((value, i) => i !== channel && value > rgb[channel] / 3)) continue
          count++
          sumX += x + 0.5
          sumY += y + 0.5
          // Compare a GPU-only raster to an empty raster at the same pose.
          // Art must occupy real geometry, not merely its own projected quad.
          if ([0, 1, 2].some((i) => Math.abs(geometry.data[offset + i] - background.data[offset + i]) > 8)) onGeometry++
        }
      }
      return {
        channel, count, onGeometry,
        errorPx: count > 0 ? Math.hypot(sumX / count - point.x, sumY / count - point.y) : null,
      }
    })
  }, { sources: screenshots.map((buffer) => buffer.toString('base64')), expected, rect: pose.rect })
}

for (const solid of solids) {
  test('moving d' + solid.sides + ' cover landmarks stay registered to independently projected physical coordinates', async ({ page }, testInfo) => {
    await page.clock.install()
    const root = await installGridCovers(page, solid.sides)
    const now = await page.evaluate(() => Date.now())
    await page.clock.pauseAt(new Date(now + 60000))
    // The dark numeral atlas can be nearly indistinguishable from the page.
    // Yellow contrasts with the GPU raster without matching any RGB marker.
    await root.evaluate((node) => { node.style.backgroundColor = '#ffff00' })
    // DOM click avoids Playwright's actionability RAF waiting on a paused clock.
    await page.getByTestId('toggle-roll').evaluate((node) => {
      if (!(node instanceof HTMLButtonElement)) throw new Error('Missing roll control')
      node.click()
    })

    const observations = []
    const steps = solid.sides === 6 ? [16, 64] : [32, 40]
    for (let sample = 0; sample < 5; sample++) {
      await page.clock.runFor(steps[sample === 0 ? 0 : 1])
      expect(await root.getAttribute('data-motion')).toBe('tumble')
      const pose = await poseAt(page)
      const normal = rotate(solid.normal, pose.rotation)
      const offset = solid.normal.reduce((sum, n, i) => sum + n * solid.center[i], 0)
      // Only inspect when the entire marker grid is on the near-facing facet.
      // The companion unit regression covers edge-on disappearance.
      if (cameraZ * normal[2] - offset < 1.1) continue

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

      expect(await poseAt(page)).toEqual(pose)
      const result = await inspectPixels(page, [composite, geometry, background], pose, solid)
      observations.push({ sample, rotation: pose.rotation, result })
      await testInfo.attach('composite-' + sample, { body: composite, contentType: 'image/png' })
      await testInfo.attach('geometry-' + sample, { body: geometry, contentType: 'image/png' })
    }
    await testInfo.attach('registration-measurements', {
      body: JSON.stringify(observations, null, 2), contentType: 'application/json',
    })
    expect(observations.length, 'must compare multiple near-facing moving poses').toBeGreaterThanOrEqual(3)
    expect(new Set(observations.map((entry) => entry.rotation.join(','))).size).toBeGreaterThanOrEqual(3)
    for (const observation of observations) {
      for (const marker of observation.result) {
        expect(marker.count, JSON.stringify(observation)).toBeGreaterThan(8)
        expect(marker.errorPx, JSON.stringify(observation)).not.toBeNull()
        expect(marker.errorPx ?? Infinity, JSON.stringify(observation)).toBeLessThan(5)
        expect(marker.onGeometry / marker.count, JSON.stringify(observation)).toBeGreaterThan(0.95)
      }
    }
  })
}

test('capture native-clock tumble for compositor investigation', async ({ page }, testInfo) => {
  const root = await installGridCovers(page)
  await page.getByTestId('toggle-roll').click()
  await expect(root).toHaveAttribute('data-motion', 'tumble')
  const samples = []
  for (let i = 0; i < 8; i++) {
    const before = await poseAt(page)
    const pixels = await page.screenshot({ scale: 'css' })
    const after = await poseAt(page)
    samples.push({ i, before, after })
    await testInfo.attach('live-tumble-' + i, { body: pixels, contentType: 'image/png' })
  }
  await testInfo.attach('live-pose-brackets', { body: JSON.stringify(samples, null, 2), contentType: 'application/json' })
  expect(new Set(samples.flatMap(({ before, after }) =>
    [before.rotation.join(','), after.rotation.join(',')])).size).toBeGreaterThan(2)
  // Pose brackets are evidence, not an exact screenshot-to-rAF timestamp.
  // Do not infer or certify temporal synchronization from this capture alone.
})

/**
 * Same-screenshot reference: paint two rings into the real GPU atlas before
 * it is uploaded, then put two differently colored dots at the corresponding
 * positions in the DOM artwork. Unlike reading data-die-rotation before/after
 * a screenshot, this observes the actual presented pose of BOTH layers.
 *
 * Transparent diagnostic artwork and seams expose the GPU fiducials. This
 * isolates registration of the two compositors; it is not a fidelity test of
 * the normal opaque artwork or the production Roll ancestor drop-shadow.
 */
const pairedMarkers = [
  { x: 100, y: 110, gpu: '#ff00ff', dom: '#ff0000' },
  { x: 290, y: 270, gpu: '#00ffff', dom: '#00ff00' },
]

test('native-clock GPU rings and DOM cover dots remain registered in the same raster', async ({ page }, testInfo) => {
  await page.addInitScript((points) => {
    const original = CanvasRenderingContext2D.prototype.fillText
    CanvasRenderingContext2D.prototype.fillText = function (
      text: string, x: number, y: number, maxWidth?: number,
    ) {
      if (maxWidth === undefined) original.call(this, text, x, y)
      else original.call(this, text, x, y, maxWidth)
      // Only the d6 fixture atlas (3x2 tiles, default tileSize=256),
      // first face's fallback numeral. No production renderer is replaced.
      if (this.canvas.width !== 768 || this.canvas.height !== 512 || text !== '1' || x !== 128 || y !== 128) return
      this.save()
      for (const point of points) {
        const u = 0.5 + (point.x / 400 - 0.5) * 0.93
        const v = 0.5 + (point.y / 400 - 0.5) * 0.93
        this.strokeStyle = point.gpu
        this.lineWidth = 6
        this.beginPath()
        this.arc(256 * (0.045 + 0.91 * u), 256 * (0.045 + 0.91 * v), 14, 0, Math.PI * 2)
        this.stroke()
      }
      this.restore()
    }
  }, pairedMarkers)

  const root = await installGridCovers(page)
  await root.locator('.dice-art-layer').evaluate(async (layer, points) => {
    for (const seam of layer.querySelectorAll<HTMLElement>('[data-die-seam]')) {
      seam.style.background = 'transparent'
    }
    for (const image of layer.querySelectorAll('img')) {
      const dots = image.dataset.dieFace === '1' ? points.map((point) =>
        '<circle cx="' + point.x + '" cy="' + point.y + '" r="11" fill="' + point.dom + '"/>',
      ).join('') : ''
      image.src = 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(
        '<svg xmlns="http://www.w3.org/2000/svg" width="400" height="600">' + dots + '</svg>',
      )
      await image.decode()
    }
  }, pairedMarkers)

  const rect = (await poseAt(page)).rect
  const observations = []
  // First establish a positive control: with the die at rest both GPU
  // rings and DOM dots must be present and aligned, or the probe is invalid.
  const capture = async (name: string) => {
    const screenshot = await page.screenshot({ scale: 'css' })
    const pairs = await page.evaluate(async ({ png, rect }) => {
      const image = new Image()
      image.src = 'data:image/png;base64,' + png
      await image.decode()
      const canvas = document.createElement('canvas')
      canvas.width = image.naturalWidth
      canvas.height = image.naturalHeight
      const context = canvas.getContext('2d')
      if (!context) throw new Error('Missing screenshot decoder')
      context.drawImage(image, 0, 0)
      const { data, width, height } = context.getImageData(0, 0, canvas.width, canvas.height)
      const centers = Array.from({ length: 4 }, () => ({ x: 0, y: 0, n: 0 }))
      for (let y = Math.max(0, Math.floor(rect.y)); y < Math.min(height, Math.ceil(rect.y + rect.height)); y++) {
        for (let x = Math.max(0, Math.floor(rect.x)); x < Math.min(width, Math.ceil(rect.x + rect.width)); x++) {
          const i = (y * width + x) * 4
          const [r, g, b] = [data[i], data[i + 1], data[i + 2]]
          // Magenta ring, red dot, cyan ring, green dot. Leave a large
          // saturation margin so the ordinary blue-gray atlas isn't counted.
          let index = -1
          if (r > 40 && b > 40 && Math.min(r, b) > 1.7 * g) index = 0
          else if (r > 55 && r > 2.5 * Math.max(g, b)) index = 1
          else if (g > 40 && b > 40 && Math.min(g, b) > 1.7 * r) index = 2
          else if (g > 55 && g > 2.5 * Math.max(r, b)) index = 3
          if (index >= 0) {
            centers[index].x += x + 0.5
            centers[index].y += y + 0.5
            centers[index].n++
          }
        }
      }
      return [0, 2].map((i) => {
        const ring = centers[i], dot = centers[i + 1]
        return {
          ringPixels: ring.n, dotPixels: dot.n,
          distance: ring.n > 8 && dot.n > 8
            ? Math.hypot(ring.x / ring.n - dot.x / dot.n, ring.y / ring.n - dot.y / dot.n)
            : null,
        }
      })
    }, { png: screenshot.toString('base64'), rect })
    await testInfo.attach(name, { body: screenshot, contentType: 'image/png' })
    return pairs
  }

  const stationary = await capture('paired-stationary')
  for (const pair of stationary) {
    expect(pair.distance, 'positive control: both real GPU and DOM landmarks must render').not.toBeNull()
    expect(pair.distance ?? Infinity).toBeLessThan(3)
  }

  // Normal native requestAnimationFrame, not a controlled clock. Idle motion
  // keeps the front face visible long enough to collect multiple rasters;
  // tumble captures then stress the high-angular-velocity path.
  await page.getByTestId('toggle-freeze').click()
  const idlePoses = new Set<string>()
  for (let i = 0; i < 6; i++) {
    idlePoses.add((await poseAt(page)).rotation.join(','))
    observations.push({ phase: 'idle', sample: i, pairs: await capture('paired-idle-' + i) })
  }
  expect(idlePoses.size).toBeGreaterThan(2)

  await page.getByTestId('toggle-roll').click()
  await expect(root).toHaveAttribute('data-motion', 'tumble')
  for (let i = 0; i < 12; i++) {
    observations.push({ phase: 'tumble', sample: i, pairs: await capture('paired-tumble-' + i) })
  }
  await testInfo.attach('same-raster-registration', {
    body: JSON.stringify({ stationary, observations }, null, 2), contentType: 'application/json',
  })
  const comparable = observations.filter(({ pairs }) => pairs.every(({ distance }) => distance !== null))
  expect(comparable.filter(({ phase }) => phase === 'idle').length).toBeGreaterThanOrEqual(3)
  expect(comparable.filter(({ phase }) => phase === 'tumble').length,
    'must capture at least one fast-moving frame with both marker pairs').toBeGreaterThan(0)
  for (const observation of comparable) {
    for (const pair of observation.pairs) {
      expect(pair.distance ?? Infinity, JSON.stringify(observation)).toBeLessThan(4)
    }
  }
})
