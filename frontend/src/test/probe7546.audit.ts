import { expect, test } from './fixtures'
import { FIXTURE_COVER_URL, openRollPage } from './rollStageFixtures'

test('probe 7546 whole screen below floor', async ({ page }) => {
  const viewport = page.viewportSize()
  if (!viewport) throw new Error('no viewport')
  await openRollPage(page, viewport, { value: 6 }, {
    coverUrl: FIXTURE_COVER_URL,
    offers: [{ threadId: 1, issueId: 10, title: 'Stage Comic 1', issueNumber: '1',
      result: 1, explanation: 'Next unread issue in your queue.' }],
  })
  await page.route('**/api/v2/issues/10/comicvine**', route => route.fulfill({ json: {
    comicvine_issue_id: '34567', comicvine_url: null, series_name: 'Stage Comic 1',
    series_id: 8, issue_number: '1', name: 'The Glass City', description: null,
    image_url: null, cover_date: '2020-04-01', store_date: null,
    creators: [{ name: 'Robin Vale', roles: ['writer'] }], story_arcs: [],
  } }))
  const die = page.locator('#main-die-3d')
  await expect(die).toBeEnabled()
  await die.click()
  const result = page.getByRole('region', { name: 'Your next comic' })
  await expect(result.getByRole('button', { name: 'Read it' })).toBeEnabled({ timeout: 30000 })
  // Radar under 13px across the main content, excluding the nav/die-shell chrome.
  const small = await page.evaluate(() => [...document.querySelectorAll('main *, [role="main"] *')]
    .flatMap(node => {
      if (!(node instanceof HTMLElement)) return []
      const own = [...node.childNodes].some(n => n.nodeType === 3 && n.textContent?.trim())
      if (!own) return []
      const size = parseFloat(getComputedStyle(node).fontSize)
      if (size >= 13) return []
      const r = node.getBoundingClientRect()
      if (r.width === 0 || r.height === 0) return []
      return [{ tag: node.tagName, size, cls: node.className.toString().slice(0, 100),
        text: (node.textContent || '').trim().slice(0, 50) }]
    }))
  console.log('SMALL', JSON.stringify({ viewport, small }, null, 1))
})
