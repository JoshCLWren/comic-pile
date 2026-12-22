// Real Roll fixture and production renderer. Page time advances explicitly;
// the test, not a running timer or the network, releases the winning offer.
import { test, expect } from './fixtures'
import { openRollPage, FIXTURE_COVER_URL } from './rollStageFixtures'

test('#7527: reduced motion keeps the die still and fades to the winner', async ({ page }, info) => {
  const viewport = page.viewportSize()
  if (!viewport) throw new Error('Expected an audit viewport')
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await page.clock.install({ time: new Date('2026-01-01T00:00:00Z') })
  await openRollPage(page, viewport, { value: 6 }, { coverUrl: FIXTURE_COVER_URL,
    offers: [{ threadId: 1, issueId: 10, title: 'Stage Comic 1', issueNumber: '1', result: 1, dieSize: 6 }] })
  const trigger = page.getByTestId('main-die-3d')
  const die = trigger.locator('.dice-3d')
  await expect(die.locator('img[data-die-face="1"][data-state="loaded"]')).toHaveCount(1)
  await expect(die).toHaveAttribute('data-motion', 'idle')
  await page.clock.pauseAt(new Date('2026-01-01T00:05:00Z'))
  const idle = await die.getAttribute('data-die-rotation')
  if (!idle) throw new Error('Expected a rendered idle die pose')
  await trigger.hover()
  await page.clock.runFor(500)
  await expect(die).toHaveAttribute('data-die-rotation', idle)
  await page.mouse.move(0, 0)

  let release!: () => void
  const held = new Promise<void>(resolve => { release = resolve })
  let arrived!: () => void
  const requested = new Promise<void>(resolve => { arrived = resolve })
  await page.route('**/api/v2/roll/offer', async route => {
    if (route.request().method() === 'POST') { arrived(); await held }
    await route.fallback()
  })
  const response = page.waitForResponse(r => r.url().endsWith('/api/v2/roll/offer') && r.request().method() === 'POST')
  const observedTransition = die.evaluate(element => new Promise(resolve => {
    const observer = new MutationObserver(() => {
      const before = element.querySelector(':scope > .dice-face-before')
      const after = element.querySelector(':scope > canvas')
      if (!before || !after) return
      const styles = [before, after].map(el => {
        const css = getComputedStyle(el)
        const timing = el.getAnimations()[0]?.effect?.getComputedTiming()
        return { name: css.animationName, durationMs: timing?.activeDuration, moving: css.translate }
      })
      observer.disconnect()
      resolve(styles)
    })
    observer.observe(element, { childList: true })
  }))
  try {
    await trigger.click()
    await requested
    const start = await page.evaluate(() => performance.now())
    await page.clock.runFor(2_000)
    expect(await page.evaluate(() => performance.now()) - start).toBe(2_000)
    await expect(die).toHaveAttribute('data-motion', 'pending')
    await expect(die).toHaveAttribute('data-die-rotation', idle)
  } finally { release() }
  await response
  await page.clock.runFor(50)
  const measured = await observedTransition
  expect(measured).toEqual([
    { name: 'reduced-die-disappear', durationMs: 200, moving: 'none' },
    { name: 'reduced-die-appear', durationMs: 200, moving: 'none' },
  ])
  await page.clock.runFor(2_000)
  await expect(page.getByRole('heading', { name: 'Stage Comic 1 #1' })).toBeVisible()
  const result = page.getByTestId('roll-rate-stage')
  await expect(result).toHaveCSS('animation-name', 'reduced-die-appear')
  await expect(result).toHaveCSS('transform', 'none')
  await info.attach('reduced-motion-timing', { body: JSON.stringify({ viewport, idle, measured }), contentType: 'application/json' })
})
