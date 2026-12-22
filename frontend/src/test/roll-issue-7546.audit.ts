import { expect, test } from './fixtures'
import { FIXTURE_COVER_URL, openRollPage } from './rollStageFixtures'

// #7496, look and feel / State 3: the comic is the headline, while credits
// and the reason are reading text, not fine print. No fixture CSS or screenshots.
test('the offered comic has a readable title, credits and reason', async ({ page }, info) => {
  const viewport = page.viewportSize()
  if (!viewport) throw new Error('A real Roll viewport is required')
  const reason = 'Next unread issue in your queue.'
  const view = { series_title: 'Stage Comic 1', issue_number: '1', story_title: 'Glass City',
    cover_url: FIXTURE_COVER_URL, cover_date: '2020-04-01', reason,
    credits: [{ role: 'writer', name: 'Robin Vale' }, { role: 'artist', name: 'Alex Moss' }],
    tags: { characters: [], teams: [], other: [] } }
  let release!: () => void
  const gate = new Promise<void>(resolve => { release = resolve })
  await page.route('**/api/v2/roll/offer', async route => { await gate; await route.fallback() })
  await openRollPage(page, viewport, { value: 6 }, { coverUrl: FIXTURE_COVER_URL,
    offers: [{ threadId: 1, issueId: 10, title: view.series_title, issueNumber: '1',
      result: 1, explanation: reason, resultView: view }] })
  await page.clock.install()
  const requested = page.waitForRequest(r => r.method() === 'POST' && r.url().endsWith('/api/v2/roll/offer'))
  const region = page.getByRole('region', { name: 'Your next comic' })
  try {
    await page.getByTestId('main-die-3d').click()
    await requested
    const heldAt = await page.evaluate(() => performance.now())
    await page.clock.runFor(2_000)
    expect(await page.evaluate(() => performance.now()) - heldAt).toBeGreaterThanOrEqual(2_000)
    await expect(region).toHaveCount(0)
  } finally { release() }
  const title = region.getByRole('heading', { name: 'Stage Comic 1 #1' })
  const credit = region.getByText('Writer: Robin Vale', { exact: true })
  const artist = region.getByText('Artist: Alex Moss', { exact: true })
  const why = region.getByText(reason, { exact: true })
  for (const item of [title, credit, artist, why]) await expect(item).toBeVisible()
  const px = (element: Element) => parseFloat(getComputedStyle(element).fontSize)
  const [titlePx, writerPx, artistPx, reasonPx] = await Promise.all(
    [title, credit, artist, why].map(item => item.evaluate(px)))
  expect(titlePx).toBeGreaterThanOrEqual(28)
  if (viewport.width === 390) expect(titlePx).toBeLessThanOrEqual(34)
  expect([writerPx, artistPx, reasonPx]).toEqual([16, 16, 16])
  await expect(region.getByText('Your next comic', { exact: true })).toHaveCSS('text-transform', 'none')
  const roleLabel = region.getByText('Your next comic', { exact: true })
  expect(await roleLabel.evaluate(px)).toBeGreaterThanOrEqual(13)
  // Larger text cannot make a 390px reader scroll sideways for the art/actions.
  expect(await region.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true)
  await expect(region.getByRole('button', { name: 'Read it', exact: true })).toBeEnabled()
  await info.attach('offer-typescale.json', { body: JSON.stringify({ viewport, titlePx, writerPx, artistPx, reasonPx }),
    contentType: 'application/json' })
})
