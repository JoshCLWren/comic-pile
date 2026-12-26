import { expect, test } from './fixtures'
import { FIXTURE_COVER_URL, openRollPage } from './rollStageFixtures'

test('#7546 next comic has readable title, body and credits at this viewport', async ({ page }) => {
  const viewport = page.viewportSize()
  if (!viewport) throw new Error('Audit requires a viewport')
  await page.clock.install({ time: new Date('2026-01-01T00:00:00Z') })
  await openRollPage(page, viewport, { value: 6 }, {
    coverUrl: FIXTURE_COVER_URL,
    offers: [{ threadId: 1, issueId: 10, title: 'Stage Comic 1', issueNumber: '1',
      result: 1, explanation: 'Next unread issue in your queue.',
      resultView: {
        series_title: 'Stage Comic 1', issue_number: '1', story_title: 'The Glass City',
        cover_url: FIXTURE_COVER_URL, cover_date: '2020-04-01', credits: [],
        tags: { characters: [], teams: [], other: [] }, reason: 'Next unread issue in your queue.',
      } }],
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
      // Same writer + artist + year that exposed the 24px phone shift in #7545.
      creators: [
        { name: 'Robin Vale', roles: ['writer'] },
        { name: 'Alex Moss', roles: ['penciller'] },
      ], story_arcs: [],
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
    await page.clock.fastForward(5_000)
  }
  expect((await response).ok()).toBe(true)
  const result = page.getByRole('region', { name: 'Your next comic' })
  const title = result.getByTestId('comic-header-title')
  await expect(title).toContainText('Stage Comic 1')
  await expect(result.getByTestId('roll-result-credits-skeleton')).toBeVisible()
  const credits = result.getByTestId('roll-result-credits')
  // The offer supplied the date already, but the creators have not arrived.
  await expect(credits.locator('time')).toHaveText('2020')
  const creditsHeld = await credits.boundingBox()
  const readItHeld = await result.getByRole('button', { name: 'Read it' }).boundingBox()
  releaseMetadata()
  await expect(credits).toContainText('Writer: Robin Vale')
  await expect(credits).toContainText('Artist: Alex Moss')
  await expect(credits.locator('time')).toHaveText('2020')
  await expect(result.getByTestId('roll-result-credits-skeleton')).toHaveCount(0)
  const layout = await credits.evaluate(el => ({
    rows: new Set([...el.querySelectorAll('p, time')].map(child => child.getBoundingClientRect().top)).size,
    visibleHeight: el.clientHeight,
    contentHeight: el.scrollHeight,
  }))
  if (viewport.width === 390) {
    expect(layout.rows, 'phone credits wrap to another row').toBeGreaterThan(1)
  }
  expect(layout.contentHeight, 'fixture credits fit without clipping').toBeLessThanOrEqual(layout.visibleHeight)
  for (const testId of ['roll-result-credits', 'roll-result-reason', 'comic-roll-result']) {
    const text = result.getByTestId(testId)
    await expect(text).toBeVisible()
    await expect(text).toHaveCSS('font-size', '16px')
  }
  // The spec's type scale: phone titles 28-34px, body 16px, nothing below 13px.
  const titleSize = await title.evaluate(el => parseFloat(getComputedStyle(el).fontSize))
  expect(titleSize, 'phone-first title size').toBeGreaterThanOrEqual(28)
  expect(titleSize, 'title size ceiling').toBeLessThanOrEqual(34)
  // Scope the type floor to the result text this PR owns (label, title,
  // story, credits, roll result, reason). DecisionCard's shared helper copy
  // and action typography remain in the broader #7546 action work outside
  // this partial PR.
  const ownedTypeSizes = await result.evaluate(el => [...el.querySelectorAll('p, time, span')]
    .flatMap(node => {
      if (!node.closest('[data-testid="decision-card"]') && node.textContent?.trim()) {
        return parseFloat(getComputedStyle(node).fontSize)
      }
      return []
    }))
  expect(ownedTypeSizes.length, 'owned result text present').toBeGreaterThan(0)
  expect(Math.min(...ownedTypeSizes), 'no type below 13px').toBeGreaterThanOrEqual(13)
  // #7546 must not re-open the #7545 jump, including wrapped credits.
  const creditsBox = await result.getByTestId('roll-result-credits').boundingBox()
  const readItBox = await result.getByRole('button', { name: 'Read it' }).boundingBox()
  expect(Math.abs((creditsBox?.height ?? 0) - (creditsHeld?.height ?? 0)), 'credits slot').toBeLessThanOrEqual(4)
  expect(Math.abs((readItBox?.y ?? 0) - (readItHeld?.y ?? 0)), 'Read it position').toBeLessThanOrEqual(4)
  await expect(result.getByRole('button', { name: 'Read it' })).toBeEnabled()
})
