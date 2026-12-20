/**
 * #7521 browser audit: hovering the idle die eases its rotation instead of
 * freezing it.
 *
 * The real Roll screen opens on the shared deterministic fixtures with every
 * `POST /api/v2/roll/offer` held for 2 s (`page.route` → wait → the fixture's
 * `route.fallback()`), as the issue asks. The browser-observable state is the
 * renderer's own `data-die-rotation` DOM attribute, sampled from
 * `requestAnimationFrame` with `performance.now()` inside the page. Angular
 * path per wall millisecond is measured before hover, while hovered (after the
 * 300 ms ease) and after the pointer leaves: hover must slow the die to the
 * ~40 % floor without ever stopping it, and leaving must restore the speed.
 *
 * The Rendered UI Audit config emulates `prefers-reduced-motion: reduce`, so
 * the hover case explicitly opts back into `no-preference`. A second case
 * keeps `reduce` and proves the untouched reduced-motion branch stays still.
 */
import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'
import { openRollPage } from './rollStageFixtures'

const OFFER_DELAY_MS = 2_000
/** The ease reaches its floor/rest after 300 ms; skip the ramp when measuring. */
const EASE_SETTLE_MS = 450
const SAMPLE_MS = 2_200
const BASELINE_MS = 1_600

const VIEWPORTS = [
  { name: 'phone-390x844', width: 390, height: 844 },
  { name: 'desktop-1440x900', width: 1440, height: 900 },
] as const

interface RotationSample {
  at: number
  x: number
  y: number
  z: number
}

interface OfferMark {
  offer: { start: number; end: number } | null
}

declare global {
  interface Window {
    /** In-page offer timing this audit reads back (#7521). */
    __roll7521?: OfferMark
  }
}

/**
 * Hold every offer for 2 s, then let the shared Roll fixtures answer it.
 * Same injection as the #7494/#7526 audits: `page.route`, wait, fall back.
 */
async function delayOffer(page: Page): Promise<void> {
  await page.route('**/api/v2/roll/offer', async (route) => {
    await page.waitForTimeout(OFFER_DELAY_MS)
    return route.fallback()
  })
}

/** Record the offer's start/end from the page's own resource timings. */
async function installOfferMark(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const marks: OfferMark = { offer: null }
    window.__roll7521 = marks
    new PerformanceObserver((list) => {
      for (const entry of list.getEntries()) {
        if (marks.offer != null || !entry.name.includes('/api/v2/roll/offer')) continue
        marks.offer = { start: entry.startTime, end: entry.startTime + entry.duration }
      }
    }).observe({ type: 'resource', buffered: true })
  })
}

/** Sample the renderer's rotation attribute for `durationMs` inside the page. */
async function sampleRotation(page: Page, durationMs: number): Promise<RotationSample[]> {
  return page.evaluate((duration) => new Promise<RotationSample[]>((resolve) => {
    const container = document.querySelector('.dice-3d')
    if (!container) throw new Error('the dice renderer is not mounted')
    const samples: RotationSample[] = []
    const startedAt = performance.now()
    const read = () => {
      const raw = container.getAttribute('data-die-rotation')
      if (raw) {
        const parts = raw.split(',').map(Number)
        samples.push({ at: performance.now(), x: parts[0], y: parts[1], z: parts[2] })
      }
      if (performance.now() - startedAt < duration) requestAnimationFrame(read)
      else resolve(samples)
    }
    requestAnimationFrame(read)
  }), durationMs)
}

interface PathSpeed {
  speed: number
  path: number
  frames: number
}

/**
 * Angular path per wall millisecond. `fromMs` drops the ease ramp so only the
 * settled speed is measured; the sample clock is the page's own.
 */
function pathSpeed(
  samples: RotationSample[],
  fromMs = 0,
): PathSpeed {
  if (samples.length < 2) return { speed: 0, path: 0, frames: samples.length }
  const kept = fromMs > 0 ? samples.filter((sample) => sample.at - samples[0].at >= fromMs) : samples
  let path = 0
  let time = 0
  for (let index = 1; index < kept.length; index += 1) {
    const previous = kept[index - 1]
    const current = kept[index]
    path += Math.hypot(current.x - previous.x, current.y - previous.y, current.z - previous.z)
    time += current.at - previous.at
  }
  return { speed: time > 0 ? path / time : 0, path, frames: kept.length }
}

for (const viewport of VIEWPORTS) {
  test(`#7521 hover eases the idle die without freezing at ${viewport.name}`, async ({ page }) => {
    // The audit lane emulates reduced motion; this case is the eased hover.
    await page.emulateMedia({ reducedMotion: 'no-preference' })
    await delayOffer(page)
    await installOfferMark(page)
    await openRollPage(page, viewport)

    const die = page.getByTestId('main-die-3d')
    await expect(die).toBeVisible()
    await expect(die).toBeEnabled()
    await expect(die).toHaveAttribute('aria-label', /Roll the dice/)
    const renderer = page.locator('.dice-3d')
    await expect(renderer).toHaveAttribute('data-motion', 'idle')
    await expect(renderer).toHaveAttribute('data-die-rotation', /-?\d+\.\d+/)

    const box = await die.boundingBox()
    expect(box).not.toBeNull()
    // The real screen: the die is a usable target inside this viewport.
    expect(box!.width).toBeGreaterThanOrEqual(44)
    expect(box!.height).toBeGreaterThanOrEqual(44)
    expect(box!.x).toBeGreaterThanOrEqual(-1)
    expect(box!.y).toBeGreaterThanOrEqual(-1)
    expect(box!.x + box!.width).toBeLessThanOrEqual(viewport.width + 1)
    expect(box!.y + box!.height).toBeLessThanOrEqual(viewport.height + 1)

    const baseline = pathSpeed(await sampleRotation(page, BASELINE_MS))
    expect(baseline.frames).toBeGreaterThan(10)
    expect(baseline.speed).toBeGreaterThan(0)

    await page.mouse.move(box!.x + box!.width / 2, box!.y + box!.height / 2)
    const hovered = pathSpeed(await sampleRotation(page, SAMPLE_MS), EASE_SETTLE_MS)

    await page.mouse.move(4, 4)
    const restored = pathSpeed(await sampleRotation(page, SAMPLE_MS), EASE_SETTLE_MS)

    // Never frozen: the hovered die keeps covering angular distance...
    expect(hovered.frames).toBeGreaterThan(10)
    expect(hovered.path).toBeGreaterThan(0.3)
    // ...at roughly the 40 % floor. The idle tour's phase varies the
    // instantaneous rate, so the ratio is bounded rather than exact.
    const hoverRatio = hovered.speed / baseline.speed
    expect(hoverRatio).toBeGreaterThan(0.25)
    expect(hoverRatio).toBeLessThan(0.55)
    // ...and leaving restores the un-hovered clock.
    const restoreRatio = restored.speed / baseline.speed
    expect(restoreRatio).toBeGreaterThan(0.7)
    expect(restoreRatio).toBeLessThan(1.35)
    expect(restored.speed).toBeGreaterThan(hovered.speed * 1.5)

    // The die stays the working Roll control: the injected 2 s offer hold is
    // measured in the page, and the offer's issue reaches the real screen.
    await die.click()
    await expect(page.getByTestId('rating-pillars-grid')).toBeVisible({
      timeout: OFFER_DELAY_MS + 20_000,
    })
    await expect(page.getByTestId('roll-workspace')).toHaveAttribute(
      'data-roll-settled-issue-id',
      '10',
      { timeout: 15_000 },
    )
    const marks = await page.evaluate(() => window.__roll7521 ?? null)
    const offer = marks?.offer ?? null
    expect(offer).not.toBeNull()
    expect(offer!.end - offer!.start).toBeGreaterThanOrEqual(OFFER_DELAY_MS - 100)
  })

  test(`#7521 reduced motion keeps the idle die still on hover at ${viewport.name}`, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'reduce' })
    await openRollPage(page, viewport)

    const die = page.getByTestId('main-die-3d')
    await expect(die).toBeVisible()
    const renderer = page.locator('.dice-3d')
    await expect(renderer).toHaveAttribute('data-motion', 'idle')
    await expect(renderer).toHaveAttribute('data-die-rotation', /-?\d+\.\d+/)

    const box = await die.boundingBox()
    expect(box).not.toBeNull()
    const before = await sampleRotation(page, 500)
    expect(before.length).toBeGreaterThan(0)

    await page.mouse.move(box!.x + box!.width / 2, box!.y + box!.height / 2)
    const hovered = await sampleRotation(page, 800)

    // The reduced-motion branch precedes hover: the pose never changes.
    const poses = new Set([...before, ...hovered].map((sample) => `${sample.x},${sample.y},${sample.z}`))
    expect(poses.size).toBe(1)
  })
}
