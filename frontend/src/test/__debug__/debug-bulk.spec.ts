import { expect } from '@playwright/test'
import { test } from '../fixtures'
import { waitForRollPageReady, createThread, authHeaders } from '../helpers'

test('debug bulk receipt', async ({ authenticatedPage: page }) => {
  const suffix = `${Date.now()}`
  const title = `Debug Series ${suffix}`
  const thread = await createThread(page, { title, issues_remaining: 3, issue_range: '1-3' })
  const headers = await authHeaders(page)
  const issuesProbe = await page.request.get(`/api/v2/threads/${thread.id}/issues`, { headers })
  console.log('ISSUES PROBE:', (await issuesProbe.json()).issues?.map((i: {issue_number: string}) => i.issue_number))

  await page.addInitScript(() => {
    const original = Storage.prototype.removeItem
    Storage.prototype.removeItem = function patched(key: string) {
      console.log('REMOVEITEM', key, new Error('trace').stack?.split('\n').slice(0, 6).join(' | '))
      original.call(this, key)
    }
    const originalClear = Storage.prototype.clear
    Storage.prototype.clear = function patchedClear() {
      console.log('STORAGE CLEAR', new Error('trace').stack?.split('\n').slice(0, 8).join(' | '))
      originalClear.call(this)
    }
  })
  await page.goto('/')
  await waitForRollPageReady(page)
  await page.locator('#main-die-3d').click()
  await expect(page.getByTestId('comic-header-title')).toContainText(title, { timeout: 15000 })
  await page.getByTestId('comic-corrections-menu').click()
  await page.getByRole('menuitem', { name: 'Fix issue number' }).click()
  const correction = page.getByTestId('issue-correction-dialog')
  await expect(correction).toBeVisible()
  await correction.getByLabel('What issue are you currently on?').fill('3')
  await correction.getByRole('button', { name: 'Review changes' }).click()
  await expect(correction.getByTestId('bulk-read-preview')).toContainText('Marking 2 issues as read before #3')
  await correction.getByRole('button', { name: 'Confirm bulk read' }).click()
  await page.waitForTimeout(1500)

  const receipts = await page.evaluate(() =>
    Object.fromEntries(
      Object.entries(window.localStorage).filter(([key]) => key.includes('issueReadOperation')),
    ),
  )
  console.log('RECEIPTS AFTER COMMIT:', JSON.stringify(receipts))

  const opResponse = await page.request.get('/api/v2/issue-read-operations/1')
  console.log('OPERATION PROBE STATUS:', opResponse.status())

  page.on('console', (m) => { if (m.text().includes('REMOVEITEM')) console.log(m.text()) })
  page.on('response', (r) => {
    if (r.url().includes('issue-read-operations')) console.log('OPS RESPONSE:', r.status(), r.url())
  })
  await page.evaluate(() => window.localStorage.setItem('debug-marker', 'kept'))
  await page.goto('/history')
  await page.waitForTimeout(3000)
  console.log('ALL STORAGE KEYS:', JSON.stringify(await page.evaluate(() => Object.keys(window.localStorage))))
  console.log('MARKER:', await page.evaluate(() => window.localStorage.getItem('debug-marker')))
  const receiptsAfter = await page.evaluate(() =>
    Object.fromEntries(
      Object.entries(window.localStorage).filter(([key]) => key.includes('issueReadOperation')),
    ),
  )
  console.log('RECEIPTS ON HISTORY:', JSON.stringify(receiptsAfter))
  const section = await page.getByTestId('bulk-read-operations').count()
  console.log('HISTORY SECTION COUNT:', section)
  expect(true).toBe(true)
})