/**
 * Issue #7364 — the spatial Roll throw on the real renderer.
 *
 * The playground hosts the production Dice3D + WebGL canvas + DOM art layer.
 * The `throw-die` control mirrors the Roll page handoff: one activation starts
 * the seeded throw, the fixture "server" answers inside the throw,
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
import { expect, test } from '@playwright/test'
import {
  FRAME_MS,
  type PoseSample,
  clickByTestId,
  expectWithinStage,
  faceOneProbeable,
  installGridCovers,
  openPlayground,
  probeRegistration,
  probeSilhouetteBounds,
  runThrow,
  samplePose,
  type PixelProbe,
} from './diceThrowProbe'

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
        if (!faceOneProbeable(sample.rotation, sample.position, sample.view)) return
        const measured = await probeRegistration(page, root, sample.at, {
          rotation: sample.rotation,
          position: sample.position,
          view: sample.view,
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
      expect(Math.min(...depths)).toBeLessThan(-6)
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
          expect(marker.count, JSON.stringify(probe)).toBeGreaterThan(4)
          expect(marker.errorPx, JSON.stringify(probe)).not.toBeNull()
          expect(marker.errorPx ?? Infinity, JSON.stringify(probe)).toBeLessThan(5)
          expect(marker.onGeometry / marker.count, JSON.stringify(probe)).toBeGreaterThan(0.95)
        }
      }
      for (const entry of containment) expectWithinStage(entry.bounds, settled.stage)

      // The die lies on the table with the selected comic showing.
      expect(settled.position[2]).toBeLessThan(-6)
      expect(settled.motion).toBe('settled')
      expect(settled.settledFace).toBe('1')
      expect(settled.artVisible.find((art) => art.face === 1), 'the selected comic is visible at the end').toBeDefined()
      await expect(page.getByTestId('throw-result')).toHaveAttribute('data-face', '1')
    })

    test('falls to the table, bounces with its shadow, and stays where it stops', async ({ page }, testInfo) => {
      await page.addInitScript(() => { Math.random = () => 0.37 })
      const root = await openPlayground(page, { sides: 6, fixture: 'art' })
      await page.clock.install()
      const now = await page.evaluate(() => Date.now())
      await page.clock.pauseAt(new Date(now + 60000))
      const { samples, settledIndex } = await runThrow(page, 1, async (sample) => {
        const taken = testInfo.attachments.map((attachment) => attachment.name)
        const moment = sample.position[2] < -6 && !taken.includes('table') ? 'table'
          : taken.includes('table') && sample.position[2] > -5.5 && !taken.includes('bounce') ? 'bounce' : null
        if (moment) await testInfo.attach(moment, { body: await page.screenshot(), contentType: 'image/png' })
      })
      const depths = samples.slice(0, settledIndex).map((sample) => sample.position[2])
      const hit = depths.findIndex((z, i) => z < -6 && depths[i + 1] > z)
      expect(hit, 'the die reaches the table').toBeGreaterThan(0)
      const rise = Math.max(...depths.slice(hit, hit + 14)) - depths[hit]
      expect(rise, 'the die comes back up off the table').toBeGreaterThan(0.4)
      await expect(root).toHaveAttribute('data-settled-face', '1')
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
      expect(Math.min(...depths)).toBeLessThan(-6)
      for (const sample of samples) {
        expect(sample.stage).toEqual(samples[0].stage)
        expect(sample.canvas).toEqual(samples[0].canvas)
      }

      const settled = samples[settledIndex]
      expect(containment.length, 'probe the flight and the settle frame').toBeGreaterThanOrEqual(2)
      for (const entry of containment) expectWithinStage(entry.bounds, settled.stage)
      expect(settled.position[2]).toBeLessThan(-6)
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
    expect(first.samples[first.settledIndex].position[2]).toBeLessThan(-6)

    // Resize: the fluid stage shrinks with the viewport, the canvas
    // re-resolves and the next throw still settles with no residual offset.
    await page.setViewportSize({ width: 400, height: 800 })
    await expect.poll(async () => {
      const sample = await samplePose(page, 0)
      return sample.canvas.width
    }, { timeout: 5000 }).toBeLessThan(rest.canvas.width)
    const resized = await samplePose(page, 0)
    // The die stays where it stopped until the next throw.
    expect(resized.position[2]).toBeLessThan(-6)
    const second = await runThrow(page, 1)
    const secondSettled = second.samples[second.settledIndex]
    expect(secondSettled.position[2]).toBeLessThan(-6)
    expect(secondSettled.settledFace).toBe('1')
    for (const sample of second.samples) {
      expect(sample.stage.width).toBeLessThanOrEqual(resized.stage.width + 0.5)
    }

    // Rebuild: switching denomination rebuilds the mesh and face mapping.
    await clickByTestId(page, 'die-button-20')
    await expect(root).toHaveAttribute('data-art-ready', 'true')
    await clickByTestId(page, 'value-button-20')
    // The clock is frozen: the die shows its new place on the next frame.
    await page.clock.runFor(FRAME_MS)
    const rebuilt = await samplePose(page, 0)
    expect(rebuilt.position).toEqual([0, 0, 0])
    const third = await runThrow(page, 20)
    const thirdSettled = third.samples[third.settledIndex]
    expect(thirdSettled.position[2]).toBeLessThan(-6)
    expect(thirdSettled.settledFace).toBe('20')

    // Repeated throw: a second consecutive authoritative throw settles exactly.
    await clickByTestId(page, 'value-button-7')
    const fourth = await runThrow(page, 7)
    const fourthSettled = fourth.samples[fourth.settledIndex]
    expect(fourthSettled.position[2]).toBeLessThan(-6)
    expect(fourthSettled.settledFace).toBe('7')
    await expect(page.getByTestId('throw-result')).toHaveAttribute('data-face', '7')
  })
})
