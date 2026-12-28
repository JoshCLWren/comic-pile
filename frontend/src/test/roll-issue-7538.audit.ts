import { expect, test } from './fixtures'
import { openRollPage } from './rollStageFixtures'

// Original illustrated fixture, served inline: no provider traffic or private covers.
const coverUrl = 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 400 600"><rect width="400" height="600" fill="#16383f"/>'
  + '<circle cx="280" cy="267" r="105" fill="#e8a068"/><path fill="#0d222a" d="M0 295l40-25 25 125 55-179 37 79 48-147 32 136 54-65 16 91 93-52v242H0z"/>'
  + '<path fill="#73adaf" d="M120 216l-43 213 64-151zm85-68-32 216 56-156zm86 71-31 204 43-142z"/>'
  + '<path fill="#efd9ae" d="M0 465l400-85v7L0 488zm0 29 400-98v2L0 505z"/>'
  + '<g fill="#f8e8ca" font-family="serif"><text x="22" y="64" font-size="54">THE GLASS</text>'
  + '<text x="19" y="132" font-size="84">CITY</text><text x="25" y="564" font-size="19">VALE  /  MOSS</text>'
  + '<text x="346" y="562" font-size="24">01</text></g></svg>')

const view = {
  series_title: 'Stage Comic 1', issue_number: '1', story_title: 'The Glass City',
  cover_url: coverUrl, cover_date: '2020-04-01',
  credits: [{ role: 'writer', name: 'Robin Vale' }, { role: 'artist', name: 'Alex Moss' }],
  reason: 'Next unread issue in your queue.', tags: { characters: [], teams: [], other: [] },
}

// The audit config runs the same reader journey in its 390px and 1440px projects.
test('a held offer reveals the comic before asking for a rating', async ({ page }, info) => {
  const viewport = page.viewportSize()
  if (!viewport) throw new Error('The rendered audit requires a viewport')
  const writes: string[] = []
  page.on('request', request => {
    if (['PATCH', 'PUT', 'DELETE', 'POST'].includes(request.method())) writes.push(new URL(request.url()).pathname)
  })
  let releaseOffer!: () => void
  const gate = new Promise<void>(resolve => { releaseOffer = resolve })
  await page.route('**/api/v2/roll/offer', async route => { await gate; await route.fallback() })
  await openRollPage(page, viewport, { value: 6 }, { coverUrl: coverUrl,
    offers: [{ threadId: 1, issueId: 10, title: view.series_title, issueNumber: '1', result: 1,
      explanation: view.reason, resultView: view }] })
  await page.clock.install()
  const requested = page.waitForRequest(r => r.method() === 'POST' && new URL(r.url()).pathname === '/api/v2/roll/offer')
  const die = page.getByTestId('main-die-3d')
  await expect(die).toBeEnabled()
  await die.click()
  await requested
  const heldAt = await page.evaluate(() => performance.now())
  await page.clock.runFor(2000)
  const offer = page.getByRole('region', { name: 'Your next comic' })
  await expect(offer).toHaveCount(0)
  await expect(page.locator('#rating-input')).toHaveCount(0)
  const releasedAt = await page.evaluate(() => performance.now())
  releaseOffer()
  await expect(offer.getByRole('heading', { name: 'Stage Comic 1 #1' })).toBeVisible()
  const shownAt = await page.evaluate(() => performance.now())
  expect(releasedAt - heldAt).toBeGreaterThanOrEqual(2000)
  await info.attach('offer-timing.json', { body: JSON.stringify({ viewport, heldAt, releasedAt, shownAt }), contentType: 'application/json' })
  const cover = offer.getByRole('img', { name: 'Cover for Stage Comic 1 #1' })
  await expect(cover).toBeVisible()
  const box = await cover.boundingBox()
  expect(box?.width ?? 0).toBeGreaterThan(viewport.width < 600 ? 155 : 210)
  await expect(offer.getByText(view.story_title)).toBeVisible()
  await expect(offer.getByText('Writer: Robin Vale')).toBeVisible()
  await expect(offer.getByText('Artist: Alex Moss')).toBeVisible()
  await expect(offer.getByText('2020')).toBeVisible()
  await expect(offer.getByText(view.reason)).toBeVisible()
  await expect(offer.getByRole('button', { name: 'Snooze & roll again' })).toBeEnabled()
  await expect(offer.getByRole('button', { name: 'Cancel', exact: true })).toBeEnabled()
  await expect(page.locator('#rating-input')).toHaveCount(0)
  // Read coordinates without scrolling or clicking: the fixed nav must not hide
  // any part of a choice on the first offer frame. Locator visibility alone
  // passes when another element covers the button.
  const snooze = offer.getByRole('button', { name: 'Snooze & roll again' })
  if (viewport.width === 390) {
    const nav = await page.getByRole('navigation', { name: 'Mobile navigation' }).boundingBox()
    if (!nav) throw new Error('Missing mobile navigation')
    for (const name of ['Read it', 'Snooze & roll again', 'Cancel']) {
      const rect = await offer.getByRole('button', { name, exact: true }).boundingBox()
      if (!rect) throw new Error('Missing offer action: ' + name)
      expect(rect.y, name).toBeGreaterThanOrEqual(0)
      expect(rect.y + rect.height, name + ' above mobile navigation').toBeLessThanOrEqual(nav.y)
    }
  } else {
    const lineCount = await snooze.evaluate(el => {
      const range = document.createRange()
      range.selectNodeContents(el)
      return range.getClientRects().length
    })
    expect(lineCount, 'Snooze label lines on desktop').toBe(1)
  }
  await offer.getByRole('button', { name: 'Read it' }).click()
  await expect(page.locator('#rating-input')).toBeEnabled()
  await page.reload()
  await expect(page.locator('#rating-input')).toBeEnabled()
  await expect(page.getByTestId('comic-header-title').first()).toContainText('Stage Comic 1')
  expect(writes.filter(path => path.endsWith('/roll/offer'))).toHaveLength(1)
  expect(writes.filter(path => path === '/api/v2/issues/10')).toEqual([])
})

test('Cancel preserves the pool and Snooze offers Undo for the exact previous series', async ({ page }) => {
  const viewport = page.viewportSize()
  if (!viewport) throw new Error('The rendered audit requires a viewport')
  const first = { threadId: 1, issueId: 10, title: 'Stage Comic 1', issueNumber: '1', result: 1 }
  const replacement = { threadId: 2, issueId: 20, title: 'Stage Comic 2', issueNumber: '1', result: 2,
    snoozedThreadId: 1, snoozedCount: 1 }
  const writes: string[] = []
  page.on('request', req => {
    if (['POST', 'PATCH', 'DELETE'].includes(req.method())) writes.push(new URL(req.url()).pathname)
  })
  await page.route((url) => url.pathname === '/api/v2/roll/unsnooze', route => route.fulfill({ json: { restored: false, unsnoozed_thread_id: 1 } }))
  await openRollPage(page, viewport, { value: 6 }, { offers: [first, first, replacement] })
  const die = page.getByTestId('main-die-3d')
  await die.click()
  const offer = page.getByRole('region', { name: 'Your next comic' })
  await expect(offer.getByRole('button', { name: 'Read it' })).toBeEnabled()
  const beforeCancel = [...writes]
  await offer.getByRole('button', { name: 'Cancel', exact: true }).click()
  await expect(die).toBeEnabled()
  expect(writes).toEqual(beforeCancel)
  await expect(page.getByTestId('roll-candidates-trigger')).toContainText('Comics in this roll (6)')
  await die.click()
  await offer.getByRole('button', { name: 'Snooze & roll again' }).click()
  await expect(offer.getByRole('heading')).toContainText('Stage Comic 2')
  const undoRequest = page.waitForRequest(r => new URL(r.url()).pathname.endsWith('/roll/unsnooze'))
  await page.getByRole('button', { name: 'Undo', exact: true }).click()
  expect((await undoRequest).postDataJSON()).toMatchObject({ thread_id: 1 })
})
