import { expect, test } from './fixtures'
import { FIXTURE_COVER_URL, openRollPage } from './rollStageFixtures'

test('probe 7546 type sizes', async ({ page }) => {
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
  const dump = await result.evaluate(el => [...el.querySelectorAll('p, time, span, h2, button')]
    .flatMap(node => {
      const t = node.textContent?.trim()
      if (!t) return []
      const cs = getComputedStyle(node)
      return [{ tag: node.tagName, cls: (node.className || '').toString().slice(0, 120), size: cs.fontSize, lh: cs.lineHeight, text: t.slice(0, 40) }]
    }))
  const boxes = await result.evaluate(el => {
    const c = el.querySelector('[data-testid="roll-result-credits"]')
    const kids = c ? [...c.children].map(k => ({ tag: k.tagName, h: k.getBoundingClientRect().height, fs: getComputedStyle(k).fontSize, lh: getComputedStyle(k).lineHeight, text: (k.textContent || '').slice(0, 20) })) : []
    return { credits: c?.getBoundingClientRect().height, lh: c ? getComputedStyle(c).lineHeight : null, fs: c ? getComputedStyle(c).fontSize : null, kids }
  })
  console.log('VIEWPORT', JSON.stringify(viewport))
  console.log('BOXES', JSON.stringify(boxes, null, 1))
  console.log('DUMP', JSON.stringify(dump, null, 1))
})
