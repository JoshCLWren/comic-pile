import { expect, test } from './fixtures'
import { gateRollOffers } from './gatedRollOffers'
import { installFixtures } from './rollStageFixtures'

test('#7749 a single tap while the pool is held opens the offered comic', async ({ page }) => {
  await installFixtures(page, { value: 6 }, { eligibleCount: 1 })
  let releasePool = () => {}
  const poolGate = new Promise<void>((resolve) => { releasePool = resolve })
  const [offerGate] = await gateRollOffers(page)
  // Initial eligible IDs mount the Roll screen. Its mapped pool waits for the card batch.
  await page.route('**/api/v2/issues/cards', async route => {
    await poolGate
    await route.fallback()
  })
  const waitingOnPool = page.waitForRequest('**/api/v2/issues/cards')
  try {
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await waitingOnPool
    await page.locator('#main-die-3d').click()
    await offerGate.requested
    offerGate.release()
    await expect(page.getByTestId('comic-header-title')).toContainText('Stage Comic 1')
    await expect(page.getByText('The roll result could not be matched', { exact: false })).toHaveCount(0)
  } finally {
    releasePool()
  }
})
