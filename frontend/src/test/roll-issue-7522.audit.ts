// Real Roll screen and production renderer. The page clock only moves when the
// test moves it, and the test, not the network, releases the winning offer.
import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'
import { FIXTURE_COVER_URL, openRollPage } from './rollStageFixtures'

const STEP_MS = 100

interface Landing { braking?: number; ms?: number; issue?: string }

async function holdOffers(page: Page) {
  const keys: string[] = []
  let release!: () => void
  const held = new Promise<void>(resolve => { release = resolve })
  await page.route('**/api/v2/roll/offer', async route => {
    if (route.request().method() === 'POST') {
      keys.push(route.request().postDataJSON().idempotency_key)
      await held
    }
    await route.fallback()
  })
  return { keys, release }
}

for (const answerAt of [2_000, 8_000]) {
  test(`#7522 the die waits over the wall, then rolls, for an answer after ${answerAt} ms`, async ({ page }, info) => {
    const viewport = page.viewportSize()
    if (!viewport) throw new Error('An audit viewport is required')
    await page.emulateMedia({ reducedMotion: 'no-preference' })
    await page.clock.install({ time: new Date('2026-01-01T00:00:00Z') })
    await openRollPage(page, viewport, { value: 6 }, { coverUrl: FIXTURE_COVER_URL,
      offers: [{ threadId: 1, issueId: 10, title: 'Stage Comic 1', issueNumber: '1', result: 1, dieSize: 6 }] })
    const trigger = page.getByTestId('main-die-3d')
    const die = trigger.locator('.dice-3d')
    await expect(die.locator('img[data-die-face="1"][data-state="loaded"]')).toHaveCount(1)
    await expect(die).toHaveAttribute('data-motion', 'idle')
    await page.clock.pauseAt(new Date('2026-01-01T00:10:00Z'))
    const offer = await holdOffers(page)
    await trigger.click()
    await expect.poll(() => offer.keys.length).toBe(1)

    const read = () => die.evaluate(node => ({
      phase: node.getAttribute('data-motion'),
      rotation: node.getAttribute('data-die-rotation'),
      position: node.getAttribute('data-die-position'),
    }))
    const samples: Array<Awaited<ReturnType<typeof read>> & { at: number }> = []
    for (let at = STEP_MS; at <= answerAt; at += STEP_MS) {
      // One drawn frame per sample: the app's 10 s request limit runs on real time.
      await page.clock.fastForward(STEP_MS)
      samples.push({ at, ...await read() })
    }
    const rolling = samples.filter(sample => sample.at < 6_000)
    expect(rolling.filter(sample => sample.phase !== 'tumble')).toEqual([])
    expect(await trigger.evaluate(node => getComputedStyle(node).opacity)).toBe('1')
    // Held over the leaning wall, turning gently in one place, until its comic is known.
    const places = rolling.map(sample => (sample.position ?? '').split(',').map(Number))
    const held = places.slice(5)
    for (const axis of [0, 1, 2]) {
      const line = held.map(place => place[axis])
      expect(Math.max(...line) - Math.min(...line)).toBeLessThan(0.01)
    }
    expect(new Set(rolling.map(sample => sample.rotation)).size).toBe(rolling.length)
    const wall = page.locator('.ambient-cover-canvas__grid')
    if (await wall.count()) expect(await wall.evaluate(node => node.style.transform)).toContain('matrix3d')

    if (answerAt > 6_000) {
      expect(samples.at(-1)?.phase).toBe('pending')
      await expect(page.getByText('Still finding your comic…')).toBeVisible()
      await info.attach('late', { body: await page.screenshot(), contentType: 'image/png' })
      await page.getByRole('button', { name: 'Try again' }).click()
      await expect.poll(() => offer.keys.length).toBe(2)
      // The same key: the server can never draw a second comic for this roll.
      expect(offer.keys[1]).toBe(offer.keys[0])
      await page.clock.runFor(STEP_MS)
      expect((await read()).phase).toBe('tumble')
    } else {
      await expect(page.getByText('Still finding your comic…')).toHaveCount(0)
    }

    // Record the landing inside the page, on the clock that drives the die.
    const landing = await die.evaluateHandle(node => {
      const result: Landing = {}
      const observer = new MutationObserver(() => {
        if (result.braking == null && node.getAttribute('data-motion') === 'spin') result.braking = performance.now()
        const issue = node.getAttribute('data-settled-issue-id')
        if (!issue || result.braking == null) return
        observer.disconnect()
        result.issue = issue
        result.ms = performance.now() - result.braking
      })
      observer.observe(node, { attributes: true })
      return result
    })
    offer.release()
    await expect(die).toHaveAttribute('data-motion', 'spin')
    const flight: number[][] = []
    for (let step = 0; step < 200 && !(await die.getAttribute('data-settled-issue-id')); step += 1) {
      await page.clock.runFor(32)
      flight.push(((await read()).position ?? '').split(',').map(Number))
    }
    const landed = await landing.jsonValue()
    expect(landed.issue).toBe('10')
    expect(landed.ms).toBeGreaterThanOrEqual(1_000)
    expect(landed.ms).toBeLessThanOrEqual(3_000)

    // Thrown onto the wall, back up off it, and then left where it stopped.
    const heights = flight.map(([, , z]) => z)
    const hit = heights.findIndex((z, i) => z < -6 && heights[i + 1] > z)
    expect(hit, 'the die reaches the wall').toBeGreaterThan(0)
    expect(Math.max(...heights.slice(hit, hit + 10)) - heights[hit], 'it bounces').toBeGreaterThan(0.4)
    const last = flight.slice(-10)
    for (const place of last) expect(place).toEqual(last[0])
    expect(last[0][2]).toBeLessThan(-6)

    await page.clock.runFor(1_500)
    await expect(page.getByRole('heading', { name: 'Stage Comic 1 #1' })).toBeVisible()
    await info.attach('throw', { body: JSON.stringify({ viewport, answerAt, landed, samples, flight }), contentType: 'application/json' })
  })
}
