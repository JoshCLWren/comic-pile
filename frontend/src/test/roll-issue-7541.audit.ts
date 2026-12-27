import { expect, test } from './fixtures'
import { createThread, gotoRollPage, waitForRollPageReady } from './helpers'

const offerDelayMs = 2_000
const questions = ['Why now?', 'Anything to read first?', 'What’s next?']

// The rendered-audit projects supply the 390px and 1440px viewports.
// Keep the real disposable-account setup and offer response from the original spec.
test('#7541: one Reading order disclosure on the Roll result', async ({ authenticatedPage: page }) => {
  await createThread(page, { title: 'Reading order sample', total_issues: 3, issues_remaining: 3 })
  await gotoRollPage(page)
  await waitForRollPageReady(page)
  let delayedOffers = 0
  let releaseOffer!: () => void
  const offerGate = new Promise<void>((resolve) => { releaseOffer = resolve })
  await page.clock.install()
  await page.route('**/api/v2/roll/offer', async (route) => {
    if (route.request().method() === 'POST') {
      delayedOffers += 1
      await offerGate
    }
    await route.continue()
  })

  const start = await page.evaluate(() => performance.now())
  await page.getByTestId('main-die-3d').click()
  const section = page.getByRole('region', { name: 'Reading order', exact: true })
  const toggle = section.getByRole('button', { name: 'Reading order', exact: true })
  await expect(section).toHaveCount(1)
  await expect(toggle).toHaveAttribute('aria-expanded', 'false')
  releaseOffer()
  await expect.poll(() => delayedOffers).toBe(1)
  await page.clock.runFor(offerDelayMs)
  expect(await page.evaluate((t) => performance.now() - t, start)).toBeGreaterThanOrEqual(offerDelayMs)
  for (const name of questions) {
    await expect(section.getByRole('heading', { name, exact: true })).toHaveCount(0)
  }

  await toggle.click()
  await expect(toggle).toHaveAttribute('aria-expanded', 'true')
  for (const name of questions) {
    await expect(section.getByRole('heading', { name, exact: true })).toBeVisible()
  }
  await expect(section.getByText('No prerequisites to read first.', { exact: true })).toBeVisible()

  await toggle.click()
  await expect(toggle).toHaveAttribute('aria-expanded', 'false')
  for (const name of questions) {
    await expect(section.getByRole('heading', { name, exact: true })).toHaveCount(0)
  }
})
