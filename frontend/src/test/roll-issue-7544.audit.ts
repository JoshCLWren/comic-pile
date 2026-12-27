import { expect, test } from './fixtures'
import { FIXTURE_COVER_URL, openRollPage } from './rollStageFixtures'

test('the reader sees the consequences, saves, and undoes the exact rating', async ({ page }, info) => {
  const viewport = page.viewportSize()
  if (!viewport) throw new Error('The Roll audit requires a viewport')
  let release!: () => void
  const held = new Promise<void>(resolve => { release = resolve })
  await page.route('**/api/v2/roll/offer', async route => { await held; await route.fallback() })
  const die = { value: 6 }
  const snapshotId = 907
  await page.route('**/api/v2/issues/10', async route => {
    if (route.request().method() !== 'PATCH') return route.fallback()
    die.value = 4
    return route.fulfill({ json: {
      issue: {
        issue_id: 10, issue_number: '1', thread_title: 'Stage Comic 1',
        status: 'read', rating: 5, read_at: '2026-12-20T00:00:00Z',
      },
      thread: { thread_id: 1, issues_remaining: 1, status: 'active', last_rating: 5 },
      read_event_created: true,
      die_after: die.value,
      undo_snapshot_id: snapshotId,
    } })
  })
  await page.route('**/api/v2/undo/snapshots/*/restore', async route => {
    expect(route.request().method()).toBe('POST')
    expect(new URL(route.request().url()).pathname).toBe(`/api/v2/undo/snapshots/${snapshotId}/restore`)
    die.value = 6
    await route.fulfill({ status: 204 })
  })
  await openRollPage(page, viewport, die, { coverUrl: FIXTURE_COVER_URL })
  const dieSize = page.getByTestId('roll-die-size-trigger')
  await expect(dieSize).toHaveText('d6')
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
  await expect(slider).toHaveAccessibleDescription(/Rate Stage Comic 1 #1 to finish\. Moves this series to the front of My Comics\. Your next die gets smaller\./)
  await slider.press('Home')
  await expect(slider).toHaveValue('0.5')
  await expect(slider).toHaveAccessibleDescription(/beyond the next roll range\. Your next die gets bigger\./)
  await slider.press('End')
  const saved = page.waitForRequest(req => req.method() === 'PATCH' && new URL(req.url()).pathname === '/api/v2/issues/10')
  await card.getByTestId('save-and-continue').click()
  expect((await saved).postDataJSON()).toMatchObject({ status: 'read', rating: 5, source: 'roll_offer' })
  await expect(card).toHaveCount(0)
  await expect(dieSize).toHaveText('d4')
  const prompt = page.getByTestId('post-rate-copy-prompt')
  await expect(prompt).toContainText('Stage Comic 1')
  await expect(prompt).toContainText('5/5')
  const restored = page.waitForResponse(response =>
    response.request().method() === 'POST'
    && new URL(response.url()).pathname === `/api/v2/undo/snapshots/${snapshotId}/restore`
  )
  await prompt.getByRole('button', { name: 'Undo this rating' }).click()
  expect((await restored).status()).toBe(204)
  await expect(prompt).toHaveCount(0)
  await expect(dieSize).toHaveText('d6')
  await info.attach('offer-delay.json', { body: JSON.stringify({ viewport, elapsed }), contentType: 'application/json' })
})
