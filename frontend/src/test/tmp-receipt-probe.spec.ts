import { expect } from '@playwright/test'
import { test } from './fixtures'
import { authHeaders, createThread } from './helpers'

test('probe bulk read receipt', async ({ authenticatedPage: page }) => {
  const suffix = `${Date.now()}`
  const seriesTitle = `Synthetic Probe ${suffix}`
  const thread = await createThread(page, {
    title: seriesTitle,
    issues_remaining: 3,
    issue_range: '1-3',
  })
  const headers = await authHeaders(page)
  const seen: string[] = []
  page.on('response', (response) => {
    if (response.url().includes('issue-read-operations') || response.url().includes('issue-read-markers')) {
      seen.push(`${response.status()} ${response.request().method()} ${response.url()}`)
    }
  })

  await page.goto('/')
  await expect(page.getByTestId('roll-stage')).toBeVisible()
  await page.locator('#main-die-3d').click()
  await expect(page.getByTestId('comic-header-title')).toContainText(seriesTitle, { timeout: 15000 })
  await page.getByTestId('comic-corrections-menu').click()
  await page.getByRole('menuitem', { name: 'Fix issue number' }).click()
  const correction = page.getByTestId('issue-correction-dialog')
  await expect(correction).toBeVisible()
  await correction.getByLabel('What issue are you currently on?').fill('3')
  await correction.getByRole('button', { name: 'Review changes' }).click()
  await correction.getByRole('button', { name: 'Confirm bulk read' }).click()
  await expect(correction).toBeHidden()

  const keys = await page.evaluate(() => {
    const out: string[] = []
    for (let i = 0; i < window.localStorage.length; i += 1) out.push(window.localStorage.key(i) ?? '')
    return out
  })
  console.log('PROBE keys:', JSON.stringify(keys))
  console.log('PROBE responses:', JSON.stringify(seen))
  const response = await page.request.get(`/api/v2/threads/${thread.id}/issues`, { headers })
  console.log('PROBE statuses:', JSON.stringify(await response.json()))
})
