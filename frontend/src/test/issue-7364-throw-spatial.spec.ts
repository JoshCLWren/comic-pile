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
import { expect, test, type Page } from '@playwright/test'
import {
  rootSelector,
  type PoseSample,
  expectWithinStage,
  faceOneProbeable,
  installGridCovers,
  probeRegistration,
  probeSilhouetteBounds,
  samplePose,
  type PixelProbe,
  type Rect,
} from './diceThrowProbe'

const FRAME_MS = 16


/** d6 reference from the #6046 diagnostic: face 1 is a square on z=+0.9. */

/** Three uses XYZ Euler order; apply the rightmost rotation first. */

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

/** Swap every cover for a grid SVG; face 1 carries colored landmark dots. */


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
      let probeCount = 0
      const probe = async (sample: PoseSample, phase: 'flight' | 'settled') => {
        if (phase === 'flight' && probeCount >= 3) return
        if (!faceOneProbeable(sample.rotation)) return
        const measured = await probeRegistration(page, root, sample.at, {
          rotation: sample.rotation,
          position: sample.position,
          rect: sample.canvas,
        })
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
        // SAFETY: diceThrowProbe writes one {count, errorPx, onGeometry} record per detected marker into result.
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

    test('projects a readable contact and rebound against a fixed backdrop', async ({ page }, testInfo) => {
      test.skip(viewport.name !== 'phone')
      await page.addInitScript(() => { Math.random = () => 0.37 })
      const root = await openPlayground(page, { sides: 6, fixture: 'art' })
      const shadow = root.locator('[data-die-contact-shadow]')
      const resting = await probeSilhouetteBounds(page, root)
      if (!resting) throw new Error('Missing resting silhouette')
      const diameter = resting.maxY - resting.minY
      await testInfo.attach('start', { body: await page.screenshot(), contentType: 'image/png' })

      await page.clock.install()
      const now = await page.evaluate(() => Date.now())
      await page.clock.pauseAt(new Date(now + 60000))
      const frames: Array<{ opacity: number; at: number; x: number; y: number }> = []
      let contactBottom: number | undefined
      let reboundBottom: number | undefined
      const { settledIndex } = await runThrow(page, 1, async (sample, phase) => {
        if (phase === 'settled' || !(await shadow.isVisible())) return
        const opacity = Number(await shadow.evaluate((node) => getComputedStyle(node).opacity))
        const box = await shadow.boundingBox()
        if (box) frames.push({ at: sample.at, opacity, x: box.x, y: box.y })
        // Retain positive evidence on a passing run; automatic video/trace
        // retention only applies when the regression lane fails.
        const peakSeen = frames.some((frame) => frame.opacity >= 0.86)
        const names = testInfo.attachments.map((attachment) => attachment.name)
        const evidence = opacity >= 0.86 && !names.includes('contact')
          ? 'contact'
          : peakSeen && opacity < 0.49 && !names.includes('rebound') ? 'rebound' : null
        if (evidence) {
          await testInfo.attach(evidence, { body: await page.screenshot(), contentType: 'image/png' })
          const silhouette = await probeSilhouetteBounds(page, root)
          if (evidence === 'contact') contactBottom = silhouette?.maxY
          if (evidence === 'rebound') reboundBottom = silhouette?.maxY
          await testInfo.attach(evidence + '-projection', {
            body: JSON.stringify({ frameMs: sample.at, resting, silhouette, contactAnchor: box }),
            contentType: 'application/json',
          })
        }
      })
      expect(settledIndex).toBeGreaterThan(0)
      expect(diameter).toBeGreaterThan(20)
      const peak = frames.reduce<(typeof frames)[number] | undefined>(
        (best, frame) => !best || frame.opacity > best.opacity ? frame : best, undefined,
      )
      if (!peak) throw new Error('The rendered backdrop never receives an impact')
      expect(peak.opacity).toBeGreaterThanOrEqual(0.86)
      if (contactBottom === undefined || reboundBottom === undefined) throw new Error('Missing impact silhouettes')
      expect((contactBottom - reboundBottom) / diameter).toBeGreaterThan(0.025)
      expect(frames.some((frame) => frame.at > peak.at && frame.opacity < 0.49)).toBe(true)
      expect(frames.every((frame) => Math.abs(frame.x - peak.x) < 1 && Math.abs(frame.y - peak.y) < 1)).toBe(true)
      await expect(shadow).toBeHidden()
      await expect(root).toHaveAttribute('data-settled-face', '1')
      await testInfo.attach('rest', { body: await page.screenshot(), contentType: 'image/png' })
    })

    test('special-symbol throw settles on the exact face within stage bounds', async ({ page }) => {
      await page.addInitScript(() => { Math.random = () => 0.37 })
      // Face 5 is a typed Roll Again face on the actions fixture; the special
      // symbol is painted into the GPU atlas, not the DOM art layer.
      const root = await openPlayground(page, { sides: 6, face: 5, fixture: 'actions' })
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
