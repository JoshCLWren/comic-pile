import { expect, test } from './fixtures'
import { FIXTURE_COVER_URL, openRollPage } from './rollStageFixtures'

test('#7546 next comic has readable title, body and credits at this viewport', async ({ page }) => {
  const viewport = page.viewportSize()
  if (!viewport) throw new Error('Audit requires a viewport')
  await page.clock.install({ time: new Date('2026-01-01T00:00:00Z') })
  await openRollPage(page, viewport, { value: 6 }, {
    coverUrl: FIXTURE_COVER_URL,
    offers: [{ threadId: 1, issueId: 10, title: 'Stage Comic 1', issueNumber: '1',
      result: 1, explanation: 'Next unread issue in your queue.' }],
  })
  // Hold the credits read so the reserved slot can be measured before it lands.
  let releaseMetadata!: () => void
  const metadataGate = new Promise<void>(resolve => { releaseMetadata = resolve })
  await page.route('**/api/v2/issues/10/comicvine**', async route => {
    await metadataGate
    return route.fulfill({ json: {
      comicvine_issue_id: '34567', comicvine_url: null, series_name: 'Stage Comic 1',
      series_id: 8, issue_number: '1', name: 'The Glass City', description: null,
      image_url: null, cover_date: '2020-04-01', store_date: null,
      creators: [{ name: 'Robin Vale', roles: ['writer'] }], story_arcs: [],
    } })
  })
  let releaseOffer!: () => void
  const gate = new Promise<void>(resolve => { releaseOffer = resolve })
  let requested!: () => void
  const request = new Promise<void>(resolve => { requested = resolve })
  await page.route('**/api/v2/roll/offer', async route => {
    if (route.request().method() === 'POST') {
      requested()
      await gate
    }
    await route.fallback()
  })
  const die = page.locator('#main-die-3d')
  await expect(die).toBeEnabled()
  await page.clock.pauseAt(new Date('2026-01-01T00:10:00Z'))
  await die.evaluate(button => button.addEventListener('click', () => {
    document.documentElement.dataset.audit7546Start = String(performance.now())
  }, { once: true }))
  const response = page.waitForResponse(res => res.url().endsWith('/api/v2/roll/offer') && res.request().method() === 'POST')
  try {
    await die.click()
    await request
    await page.clock.runFor(2000)
    const elapsed = await page.evaluate(() => performance.now() - Number(document.documentElement.dataset.audit7546Start))
    expect(elapsed, 'in-page wait before the offer answer').toBeGreaterThanOrEqual(2000)
  } finally {
    releaseOffer()
    await page.clock.resume()
  }
  expect((await response).ok()).toBe(true)
  const result = page.getByRole('region', { name: 'Your next comic' })
  const title = result.getByTestId('comic-header-title')
  await expect(title).toContainText('Stage Comic 1')
  await expect(result.getByTestId('roll-result-credits-skeleton')).toBeVisible()
  const creditsHeld = await result.getByTestId('roll-result-credits').boundingBox()
  const readItHeld = await result.getByRole('button', { name: 'Read it' }).boundingBox()
  releaseMetadata()
  await expect(result.getByTestId('roll-result-credits')).toContainText('Writer: Robin Vale')
  for (const testId of ['roll-result-credits', 'roll-result-reason', 'comic-roll-result']) {
    const text = result.getByTestId(testId)
    await expect(text).toBeVisible()
    await expect(text).toHaveCSS('font-size', '16px')
  }
  // The spec's type scale: phone titles 28-34px, body 16px, nothing below 13px.
  const titleSize = await title.evaluate(el => parseFloat(getComputedStyle(el).fontSize))
  expect(titleSize, 'phone-first title size').toBeGreaterThanOrEqual(28)
  expect(titleSize, 'title size ceiling').toBeLessThanOrEqual(34)
  const smallestType = await result.evaluate(el => Math.min(...[...el.querySelectorAll('p, time, span')]
    .filter(node => node.textContent?.trim())
    .map(node => parseFloat(getComputedStyle(node).fontSize))))
  expect(smallestType, 'no type below 13px').toBeGreaterThanOrEqual(13)
  // #7546 must not re-open the #7545 jump: the credits line keeps its 20px slot.
  const creditsBox = await result.getByTestId('roll-result-credits').boundingBox()
  const readItBox = await result.getByRole('button', { name: 'Read it' }).boundingBox()
  expect(Math.abs((creditsBox?.height ?? 0) - (creditsHeld?.height ?? 0)), 'credits slot').toBeLessThanOrEqual(4)
  expect(Math.abs((readItBox?.y ?? 0) - (readItHeld?.y ?? 0)), 'Read it position').toBeLessThanOrEqual(4)
  await expect(result.getByRole('button', { name: 'Read it' })).toBeEnabled()
})
