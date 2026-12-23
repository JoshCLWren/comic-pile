import { expect, test } from './fixtures'
import { FIXTURE_COVER_URL, openRollPage } from './rollStageFixtures'

test('the reader sees the exact comic, queue change and die before saving', async ({ page }, info) => {
  const viewport = page.viewportSize()
  if (!viewport) throw new Error('The Roll audit requires a viewport')
  let release!: () => void
  const held = new Promise<void>(resolve => { release = resolve })
  await page.route('**/api/v2/roll/offer', async route => { await held; await route.fallback() })
  await openRollPage(page, viewport, { value: 6 }, { coverUrl: FIXTURE_COVER_URL })
  await page.clock.install()
  const requested = page.waitForRequest(req => req.method() === 'POST' && new URL(req.url()).pathname === '/api/v2/roll/offer')
  await page.getByTestId('main-die-3d').click()
  await requested
  const start = await page.evaluate(() => performance.now())
  await page.clock.runFor(2000)
  await expect(page.locator('#rating-input')).toHaveCount(0)
  const elapsed = await page.evaluate(() => performance.now()) - start
  expect(elapsed).toBeGreaterThanOrEqual(2000)
  release()
  const offer = page.getByRole('region', { name: 'Your next comic' })
  await expect(offer.getByRole('heading')).toContainText('Stage Comic 1 #1')
  await offer.getByRole('button', { name: 'Read it' }).click()
  const card = page.getByTestId('decision-card')
  const slider = card.getByRole('slider')
  await expect(slider).toBeEnabled()
  await slider.press('End')
  await expect(slider).toHaveValue('5')
  await expect(slider).toHaveAccessibleDescription(/Rate Stage Comic 1 #1 to finish\. Moves this series to the front of the queue\. Your next die gets smaller\./)
  await slider.press('Home')
  await expect(slider).toHaveValue('0.5')
  await expect(slider).toHaveAccessibleDescription(/beyond the next roll range\. Your next die gets bigger\./)
  await slider.press('End')
  const saved = page.waitForRequest(req => req.method() === 'PATCH' && new URL(req.url()).pathname === '/api/v2/issues/10')
  await card.getByTestId('save-and-continue').click()
  expect((await saved).postDataJSON()).toMatchObject({ status: 'read', rating: 5, source: 'roll_offer' })
  await expect(card).toHaveCount(0)
  await info.attach('offer-delay.json', { body: JSON.stringify({ viewport, elapsed }), contentType: 'application/json' })
})
