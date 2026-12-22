import { setTimeout as delayResponse } from 'node:timers/promises'
import { expect, test } from './fixtures'
import { installFixtures } from './rollStageFixtures'

test('#7749 a single tap while the pool is held opens the offered comic', async ({ page }) => {
  await installFixtures(page, { value: 6 }, { eligibleCount: 1 })
  let releasePool = () => {}
  const gate = new Promise<void>((resolve) => { releasePool = resolve })
  await page.route('**/api/v2/roll/offer', async route => {
    await delayResponse(2_000)
    await route.fallback()
  })
  let offers = 0
  page.on('request', request => {
    if (request.method() === 'POST' && new URL(request.url()).pathname.endsWith('/roll/offer')) offers++
  })
  // Initial eligible IDs mount the Roll screen. Its mapped pool waits for the card batch.
  await page.route('**/api/v2/issues/cards', async route => {
    await gate
    await route.fallback()
  })
  const waitingOnPool = page.waitForRequest('**/api/v2/issues/cards')
  try {
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await waitingOnPool
    await page.locator('#main-die-3d').click()
    await expect(page.getByTestId('comic-header-title')).toContainText('Stage Comic 1')
    await expect(page.getByText('The roll result could not be matched', { exact: false })).toHaveCount(0)
    expect(offers).toBe(1)
  } finally {
    releasePool()
  }
})
