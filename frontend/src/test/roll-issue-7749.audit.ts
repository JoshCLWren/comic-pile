import { expect, test } from './fixtures'
import { gateRollOffers } from './gatedRollOffers'
import { installFixtures } from './rollStageFixtures'

test('#7749 a single tap while the pool is held opens the offered comic', async ({ page }) => {
  await installFixtures(page, { value: 6 }, { eligibleCount: 1 })
  let releasePool = () => {}
  const poolGate = new Promise<void>((resolve) => { releasePool = resolve })
  const offerGates = await gateRollOffers(page)
  const [offerGate] = offerGates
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
    // The offer is still held: a single tap has not opened the comic yet.
    await expect(page.getByTestId('comic-header-title')).toBeHidden()
    offerGate.release()
    await expect(page.getByTestId('comic-header-title')).toContainText('Stage Comic 1')
    await expect(page.getByText('The roll result could not be matched', { exact: false })).toHaveCount(0)
    // Exactly one offer was posted; the single tap must not roll twice.
    expect(offerGates.posts()).toBe(1)
  } finally {
    releasePool()
  }
})
