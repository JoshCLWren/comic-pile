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
const rootSelector = '[data-testid="dice-playground-canvas"] .dice-3d'
const cameraZ = 4 // playground uses the Dice3D default, not Roll hero framing
const radius = 0.9
const inset = 0.93

interface Pose {
  rotation: number[]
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

function referencePoint(marker: typeof markers[number], pose: Pose) {
  // d6 face 1 is the +z square. Its portrait artwork uses the top
  // 400x400 of a 400x600 image, preserving source aspect ratio.
  const local = [
    radius * inset * (marker.x / 200 - 1),
    radius * inset * (1 - marker.y / 200),
    radius,
  ]
  const [x, y, z] = rotate(local, pose.rotation)
  const focal = pose.rect.height / (2 * Math.tan(25 * Math.PI / 180))
  return {
    x: pose.rect.x + pose.rect.width / 2 + focal * x / (cameraZ - z),
    y: pose.rect.y + pose.rect.height / 2 - focal * y / (cameraZ - z),
  }
}

async function installGridCovers(page: Page) {
  await page.goto('/dice-playground.html?fixture=art&sides=6&face=1&pool=full&stage=large')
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
  }, markers)
  return root
}

async function poseAt(page: Page): Promise<Pose> {
  return page.locator(rootSelector).evaluate((node) => {
    const canvas = node.querySelector('canvas')
    const rotation = node.getAttribute('data-die-rotation')?.split(',').map(Number)
    if (!canvas || !rotation || rotation.length !== 3 || !rotation.every(Number.isFinite)) {
      throw new Error('Missing physical pose')
    }
    const { x, y, width, height } = canvas.getBoundingClientRect()
    return { rotation, rect: { x, y, width, height } }
  })
}

async function inspectPixels(page: Page, screenshots: Buffer[], pose: Pose) {
  const expected = markers.map((marker) => referencePoint(marker, pose))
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

test('moving d6 cover landmarks stay registered to independently projected physical coordinates', async ({ page }, testInfo) => {
  await page.clock.install()
  const root = await installGridCovers(page)
  const now = await page.evaluate(() => Date.now())
  await page.clock.pauseAt(new Date(now + 1000))
  // DOM click avoids Playwright's actionability RAF waiting on a paused clock.
  await page.getByTestId('toggle-roll').evaluate((node) => {
    if (!(node instanceof HTMLButtonElement)) throw new Error('Missing roll control')
    node.click()
  })

  const observations = []
  for (let sample = 0; sample < 5; sample++) {
    await page.clock.runFor(sample === 0 ? 16 : 64)
    const pose = await poseAt(page)
    const normal = rotate([0, 0, 1], pose.rotation)
    // Only inspect when the entire marker grid is on the near-facing square.
    // The companion unit regression covers edge-on disappearance.
    if (cameraZ * normal[2] - radius < 1.1) continue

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
    const result = await inspectPixels(page, [composite, geometry, background], pose)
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
