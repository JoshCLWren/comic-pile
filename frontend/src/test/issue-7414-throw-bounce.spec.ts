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
import { expect, test, type Page } from '@playwright/test'
import { throwContactShadowOpacity } from '../components/diceThrowContactShadow'
import { THROW_CONTACT_PROGRESS } from '../components/diceThrowSpatial'
import { expectWithinStage, probeSilhouetteBounds, rootSelector, runThrow, samplePose } from './diceThrowProbe'

/** Upper bound for the initial face ease: 0.88^n of a 4 pi offset is under 0.01 at n = 56. */
const IDLE_FRAME_LIMIT = 240
/** The lowest silhouette center may lead the mesh floor touch by this share of the landing. */
const STRIKE_LEAD = 0.15
/** The contact shadow is at full strength only on [0.42, 0.52] of the landing. */
const FULL_SHADOW = 0.99

/**
 * Open the playground on the frame clock. The clock goes in before load and the
 * initial face ease runs in 16 ms steps, so the wait counts frames, not seconds.
 * In run 50608889241 the d20 art page drew about 2 frames per second and its
 * ease did not end in 15 s. The worker did not find why that page draws slowly.
 */
async function openOnFrameClock(page: Page, sides: number) {
  await page.clock.install()
  await page.goto(`/dice-playground.html?fixture=art&sides=${sides}&face=1&pool=full&stage=fluid`)
  const root = page.locator(rootSelector)
  await expect(root).toHaveAttribute('data-art-ready', 'true')
  await expect(root.locator('canvas')).toBeVisible()
  expect(await root.locator('canvas').evaluate((node) =>
    node instanceof HTMLCanvasElement && node.getContext('webgl2') !== null,
  ), 'the regression requires a real GPU canvas, not the fallback').toBe(true)
  const now = await page.evaluate(() => Date.now())
  await page.clock.pauseAt(new Date(now + 60000))
  let eased = 0
  while ((await root.getAttribute('data-motion')) !== 'idle') {
    eased += 1
    expect(eased, 'the initial face ease must reach idle on the frame clock').toBeLessThanOrEqual(IDLE_FRAME_LIMIT)
    await page.clock.runFor(16)
  }
  // Idle must hold the pose, so a throw never starts from a moving die.
  const before = (await samplePose(page, 0)).rotation.join(',')
  await page.clock.runFor(16 * 8)
  expect((await samplePose(page, 0)).rotation.join(',')).toBe(before)
  return root
}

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
      const root = await openOnFrameClock(page, sides)
      const shadow = root.locator('[data-die-contact-shadow]')
      const resting = await probeSilhouetteBounds(page, root)
      if (!resting) throw new Error('Missing resting silhouette')
      const diameter = resting.maxY - resting.minY
      const restCenter = (resting.minY + resting.maxY) / 2
      expect(diameter).toBeGreaterThan(20)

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

      // Screen y grows down. The strike is the lowest silhouette center, the rebound the highest after it.
      let contact = 0
      frames.forEach((frame, index) => { if (frame.center > frames[contact].center) contact = index })
      let apex = contact
      for (let i = contact; i < frames.length; i++) if (frames[i].center < frames[apex].center) apex = i
      const strike = (frames[contact].center - restCenter) / diameter
      const rebound = (frames[contact].center - frames[apex].center) / diameter
      const travel = Math.max(...frames.slice(0, contact).map((frame) => Math.abs(frame.center - restCenter))) / diameter
      // Production contact math: fitThrowContactFloor puts the floor touch at
      // THROW_CONTACT_PROGRESS (0.42) of the landing, and the shadow is full on
      // [0.42, 0.52]. A landing of 10 frames or more samples a full frame there.
      const landing = frames.flatMap((frame, index) => (frame.motion === 'spin' ? [index] : []))
      const plannedContact = landing[0] + Math.round(THROW_CONTACT_PROGRESS * landing.length)
      const shadowContact = frames.findIndex((frame) => frame.shadowOpacity >= FULL_SHADOW)
      const shadowHoldEnd = frames.map((frame) => frame.shadowOpacity >= FULL_SHADOW).lastIndexOf(true)
      // A tumbling die can show its lowest center before the mesh touch: run
      // 50608889241 saw the d6 strike at shadow 0.42, or progress 0.31. The
      // strike may lead the touch by STRIKE_LEAD and must not pass the hold.
      const strikeFloor = throwContactShadowOpacity(THROW_CONTACT_PROGRESS - STRIKE_LEAD)
      const timing = {
        frameMs: 16,
        settledAt: samples[settledIndex].at,
        contactAt: frames[contact].at,
        reboundAt: frames[apex].at,
        strikeBelowRest: Number(strike.toFixed(3)),
        reboundLift: Number(rebound.toFixed(3)),
        travelBeforeStrike: Number(travel.toFixed(3)),
        contactShadowOpacity: frames[contact].shadowOpacity,
        landingFrames: landing.length,
        plannedContactAt: frames[plannedContact]?.at ?? null,
        shadowContactAt: frames[shadowContact]?.at ?? null,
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
      expect(landing.length).toBeGreaterThanOrEqual(10)
      expect(shadowContact, 'the contact shadow must reach full strength').toBeGreaterThan(-1)
      expect(Math.abs(shadowContact - plannedContact)).toBeLessThanOrEqual(1)
      expect(frames[contact].shadowOpacity).toBeGreaterThanOrEqual(strikeFloor)
      expect(contact).toBeLessThanOrEqual(shadowHoldEnd)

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
