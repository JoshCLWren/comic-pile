import { setTimeout as delay } from 'node:timers/promises'
import { expect, test } from './fixtures'
import { openRollPage } from './rollStageFixtures'
import { openRollCandidates } from './rollCandidates'

test('candidate actions have single meanings and defer optional requests', async ({ page }, info) => {
  const phone = info.project.name.includes('phone')
  const observed = new Set<string>()
  await page.route('**/api/v2/issues/10/comicvine*', async route => {
    if (new URL(route.request().url()).searchParams.has('include_related')) observed.add('related')
    await route.fulfill({ json: { comicvine_issue_id: '10', series_id: 1, series_name: 'Stage Comic 1',
      issue_number: '1', name: 'Stage Comic 1', story_arcs: [],
      creators: [{ creator_id: 10, name: 'Writer Ten', roles: ['writer'] }] } })
  })
  await page.route('**/api/v2/creators/summaries*', async route => {
    observed.add('creators'); await delay(3000)
    await route.fulfill({ json: { summaries: {}, coverage: null } })
  })
  await page.route('**/api/v2/issues/10/affinity*', async route => {
    observed.add('affinity'); await delay(3000)
    await route.fulfill({ json: { issue_id: 10, status: 'insufficient_history', estimate: null, contributions: [] } })
  })
  await openRollPage(page, phone ? { width: 390, height: 700 } : { width: 1440, height: 900 })
  await openRollCandidates(page)
  await page.getByTestId('roll-candidates-dialog').getByRole('button', { name: /^Die face 1:/ }).click()
  const sheet = page.getByTestId('roll-candidate-actions-modal')
  for (const name of ['Read now', 'Stop reading Stage Comic 1', 'Snooze', 'Move to Front']) {
    await expect(sheet.getByRole('button', { name, exact: true })).toBeInViewport({ ratio: 1 })
  }
  await expect(sheet.getByRole('button', { name: 'Read in the reader' })).toHaveCount(0)
  const names = await sheet.locator('button:visible').evaluateAll(buttons => buttons.map(b => (b.getAttribute('aria-label') || b.textContent || '').trim()))
  expect(names).not.toContain('')
  expect(new Set(names).size).toBe(names.length)
  await sheet.getByRole('button', { name: 'Rate / Mark read' }).click()
  const panel = sheet.getByTestId('comic-issue-rating-editor')
  await expect(panel).toBeFocused()
  await expect(panel).toBeInViewport({ ratio: 1 })
  await panel.getByRole('button', { name: 'Cancel' }).click()
  expect([...observed]).toEqual([])
  await sheet.getByRole('button', { name: 'More', exact: true }).click()
  await expect.poll(() => [...observed].sort()).toEqual(['affinity', 'creators', 'related'])
  await sheet.getByRole('button', { name: 'Read now', exact: true }).click()
  await expect(page.getByTestId('direct-read-issue-panel').getByTestId('comic-header-title')).toContainText('Stage Comic 1')
  await expect(page.getByTestId('direct-read-issue-panel').getByTestId('comic-header-title')).toContainText('#1')
})
