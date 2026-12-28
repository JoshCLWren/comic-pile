import { expect, test } from './fixtures'
import { gateRollOffers } from './gatedRollOffers'
import { createThread, gotoRollPage, waitForRollPageReady } from './helpers'

/** The test holds the offer and moves the fake page clock this far. */
const offerDelayMs = 2_000
const questions = ['Why now?', 'Anything to read first?', 'What’s next?']

// The rendered-audit projects supply the 390px and 1440px viewports.
// Keep the real disposable-account setup and offer response from the original spec.
test('#7541: one Reading order disclosure on the Roll result', async ({ authenticatedPage: page }) => {
  await createThread(page, { title: 'Reading order sample', total_issues: 3, issues_remaining: 3 })
  await page.clock.install()
  await gotoRollPage(page)
  await waitForRollPageReady(page)
  const offers = await gateRollOffers(page)

  const start = await page.evaluate(() => performance.now())
  const section = page.getByRole('region', { name: 'Reading order', exact: true })
  try {
    await page.getByTestId('main-die-3d').click()
    await offers[0].requested
    await page.clock.runFor(offerDelayMs)
    await expect(section).toHaveCount(0)
  } finally {
    offers[0].release()
    // Resume so post-response timers/RAF fire when the real fallback response arrives.
    await page.clock.resume()
  }
  const toggle = section.getByRole('button', { name: 'Reading order', exact: true })
  await expect(section).toHaveCount(1)
  await expect(toggle).toHaveAttribute('aria-expanded', 'false')
  expect(offers.posts()).toBe(1)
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
