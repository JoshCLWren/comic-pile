import { expect } from '@playwright/test'
import { test } from './fixtures'
import { openRollPage } from './rollStageFixtures'

test('#7535 Ready shows one pool count, with other numbers behind details', async ({ page }) => {
  const viewport = page.viewportSize()
  if (!viewport) throw new Error('The audit requires a viewport')
  await page.clock.install({ time: new Date('2026-01-01T00:00:00Z') })
  await openRollPage(page, viewport, { value: 6 }, { eligibleCount: 3 })
  const status = page.getByTestId('roll-status-line')
  const count = page.getByText('3 comics in the pool', { exact: true })
  await expect(count).toHaveCount(1)
  await expect(status.getByText('3 comics in the pool', { exact: true })).toBeVisible()

  const details = status.getByText('Pool details', { exact: true })
  const faces = status.getByText('3 of 6 faces in play', { exact: true })
  await expect(faces).toBeHidden()
  await details.click()
  await expect(faces).toBeVisible()
  await details.click()
  await expect(faces).toBeHidden()

  const candidates = page.getByTestId('roll-candidates-trigger')
  await expect(candidates).toHaveAccessibleName('Candidates (3)')
  await expect(candidates.locator('.sr-only')).toHaveText('(3)')

  // Keep the die's face count accessible, not visible. Playwright considers a
  // clipped 1px screen-reader span visible, so check its rendered size too.
  const caption = page.getByTestId('roll-dice-caption')
  await expect(caption.getByText(/Face \d+ of 6/i)).toBeAttached()
  const otherCounts = page.getByText(/\b(?:Face \d+ of \d+|Rolled \d+ of d\d+|\d+ (?:of \d+ faces )?in play)\b|#\d+ in My Comics/i)
  const visibleCounts = await otherCounts.evaluateAll(nodes => nodes.filter(node => {
    const box = node.getBoundingClientRect()
    return node.checkVisibility() && box.width > 1 && box.height > 1
  }).map(node => node.textContent?.trim()))
  expect(visibleCounts).toEqual([])

  let releaseOffer!: () => void
  const gate = new Promise<void>(resolve => { releaseOffer = resolve })
  let requested!: () => void
  const offerRequested = new Promise<void>(resolve => { requested = resolve })
  let offers = 0
  await page.route('**/api/v2/roll/offer', async route => {
    if (route.request().method() === 'POST') {
      offers++
      requested()
      await gate
    }
    await route.fallback()
  })
  const die = page.locator('#main-die-3d')
  const title = page.getByTestId('comic-header-title')
  await page.clock.pauseAt(new Date('2026-01-01T00:10:00Z'))
  await die.evaluate(button => button.addEventListener('click', () => {
    document.documentElement.dataset.auditRollClick = String(performance.now())
  }, { once: true }))
  const response = page.waitForResponse(res => res.url().endsWith('/api/v2/roll/offer') && res.request().method() === 'POST')
  try {
    await die.click()
    await offerRequested
    await page.clock.fastForward(2000)
    const elapsed = await page.evaluate(() => performance.now() - Number(document.documentElement.dataset.auditRollClick))
    expect(elapsed).toBeGreaterThanOrEqual(2000)
    await expect(title).toBeHidden()
  } finally {
    releaseOffer()
  }
  expect((await response).ok()).toBe(true)
  // The response can arrive after this turn; let its landing animation finish on
  // real timers after the response is in hand. Resuming earlier jumps the paused
  // fake clock to wall-clock time and can strand the landing (#7515).
  await page.clock.resume()
  await expect(title).toContainText('Stage Comic 1')
  expect(offers).toBe(1)
})
