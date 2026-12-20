/**
 * Issue #7414: a readable strike and rebound on the real renderer.
 *
 * The playground hosts the production Dice3D, its WebGL canvas and the contact
 * shadow. A paused clock steps the throw at 16 ms, the phone frame time. Each
 * flight frame measures the rendered die silhouette from pixels, so the strike
 * and the rebound are proven in the picture and not only in the mesh pose.
 * Screenshots of take off, strike, rebound and rest are attached as evidence.
 *
 * Needs the BUILD_DICE_PLAYGROUND=1 build (audit and regression lanes only).
 * The default Playwright config ignores this spec for that reason.
 */
import { expect, test } from '@playwright/test'
import { expectWithinStage, openPlayground, probeSilhouetteBounds, runThrow, samplePose } from './diceThrowProbe'

interface FrameEvidence {
  at: number
  motion: string | null
  center: number
  bottom: number
  shadowOpacity: number
}

test.describe('throw strike and rebound at the phone stage size', () => {
  test.use({ viewport: { width: 390, height: 844 }, deviceScaleFactor: 1 })

  for (const sides of [2, 6, 20]) {
    test(`d${sides} leaves, strikes, rebounds and settles on the face`, async ({ page }, testInfo) => {
      await page.addInitScript(() => { Math.random = () => 0.37 })
      const root = await openPlayground(page, { sides, fixture: 'art' })
      const shadow = root.locator('[data-die-contact-shadow]')
      const resting = await probeSilhouetteBounds(page, root)
      if (!resting) throw new Error('Missing resting silhouette')
      const diameter = resting.maxY - resting.minY
      const restCenter = (resting.minY + resting.maxY) / 2
      expect(diameter).toBeGreaterThan(20)

      await page.clock.install()
      const now = await page.evaluate(() => Date.now())
      await page.clock.pauseAt(new Date(now + 60000))

      const frames: FrameEvidence[] = []
      const shots = new Map<number, Buffer>()
      const { samples, settledIndex } = await runThrow(page, 1, async (sample, phase) => {
        if (phase === 'settled') return
        const bounds = await probeSilhouetteBounds(page, root)
        if (!bounds) throw new Error(`Missing silhouette at ${sample.at} ms`)
        const visible = await shadow.isVisible()
        const shadowOpacity = visible ? Number(await shadow.evaluate((node) => getComputedStyle(node).opacity)) : 0
        frames.push({ at: sample.at, motion: sample.motion, center: (bounds.minY + bounds.maxY) / 2, bottom: bounds.maxY, shadowOpacity })
        shots.set(sample.at, await page.screenshot())
        expectWithinStage(bounds, sample.stage)
      })
      expect(settledIndex).toBeGreaterThan(0)

      // Screen y grows down: the strike is the lowest center, the rebound the highest after it.
      let contact = 0
      frames.forEach((frame, index) => { if (frame.center > frames[contact].center) contact = index })
      let apex = contact
      for (let i = contact; i < frames.length; i++) if (frames[i].center < frames[apex].center) apex = i
      const strike = (frames[contact].center - restCenter) / diameter
      const rebound = (frames[contact].center - frames[apex].center) / diameter
      const travel = Math.max(...frames.slice(0, contact).map((frame) => Math.abs(frame.center - restCenter))) / diameter
      const timing = {
        frameMs: 16,
        settledAt: samples[settledIndex].at,
        contactAt: frames[contact].at,
        reboundAt: frames[apex].at,
        strikeBelowRest: Number(strike.toFixed(3)),
        reboundLift: Number(rebound.toFixed(3)),
        travelBeforeStrike: Number(travel.toFixed(3)),
        contactShadowOpacity: frames[contact].shadowOpacity,
      }
      await testInfo.attach('timing', { body: JSON.stringify({ timing, frames }, null, 2), contentType: 'application/json' })
      const attach = async (name: string, at: number) => {
        const body = shots.get(at)
        if (body) await testInfo.attach(name, { body, contentType: 'image/png' })
      }
      await attach('takeoff', frames[0].at)
      await attach('strike', frames[contact].at)
      await attach('rebound', frames[apex].at)

      // Phase order on the frame clock: leave, strike, rebound, then rest.
      expect(travel).toBeGreaterThan(0.02)
      expect(frames[contact].at).toBeGreaterThan(frames[0].at)
      expect(frames[apex].at).toBeGreaterThan(frames[contact].at)
      expect(samples[settledIndex].at).toBeGreaterThan(frames[apex].at)
      expect(strike).toBeGreaterThan(0.02)
      expect(rebound).toBeGreaterThan(0.04)
      expect(frames[contact].shadowOpacity).toBeGreaterThan(0.5)

      // Rest: home position and the commanded face, with the shadow gone.
      const settled = samples[settledIndex]
      expect(settled.position).toEqual([0, 0, 0])
      expect(settled.settledFace).toBe('1')
      await expect(shadow).toBeHidden()
      const rested = await probeSilhouetteBounds(page, root)
      if (!rested) throw new Error('Missing settled silhouette')
      expect(Math.abs((rested.minY + rested.maxY) / 2 - restCenter)).toBeLessThan(1.5)
      expect((await samplePose(page, settled.at)).motion).toBe('settled')
      await testInfo.attach('rest', { body: await page.screenshot(), contentType: 'image/png' })
    })
  }
})
