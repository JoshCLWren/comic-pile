import { expect } from '@playwright/test'
import { test } from './fixtures'
import { createThread, gotoRollPage, rollPoolThreadByTitle, waitForQueueReady, SELECTORS } from './helpers'
import { openRollCandidates } from './rollCandidates'

test('debug origin focus on close', async ({ authenticatedPage }) => {
  const page = authenticatedPage
  page.on('console', (message) => {
    if (message.text().includes('panel-focus')) console.log('CONSOLE', message.text())
  })
  await createThread(page, { title: 'Focus Probe', issues_remaining: 2, total_issues: 2 })

  // Queue path
  await page.goto('/queue', { waitUntil: 'domcontentloaded' })
  await waitForQueueReady(page)
  const row = page.locator(SELECTORS.threadList.threadItem).filter({ hasText: 'Focus Probe' })
  const toggle = row.getByRole('button', { name: 'Read & Rate', exact: true })
  await toggle.focus()
  await page.keyboard.press('Enter')
  const panel = page.getByTestId('direct-read-issue-panel')
  await expect(panel).toBeVisible()
  console.log('QUEUE_AFTER_OPEN', await page.evaluate(() => {
    const el = document.activeElement as HTMLElement | null
    return el ? `${el.tagName}|${el.getAttribute('data-testid')}|${el.textContent?.slice(0, 40)}` : 'none'
  }))
  const hide = row.getByRole('button', { name: 'Hide issue actions', exact: true })
  await hide.focus()
  await page.keyboard.press('Enter')
  await expect(panel).toHaveCount(0)
  console.log('QUEUE_AFTER_CLOSE', await page.evaluate(() => {
    const el = document.activeElement as HTMLElement | null
    return el ? `${el.tagName}|${el.getAttribute('data-testid')}|${el.textContent?.slice(0, 40)}` : 'none'
  }))

  // Roll path
  await gotoRollPage(page)
  await openRollCandidates(page)
  await rollPoolThreadByTitle(page, 'Focus Probe').click()
  const sheet = page.getByTestId('roll-candidate-actions-modal')
  await sheet.getByRole('button', { name: 'Read in the reader' }).click()
  const manual = page.getByTestId('direct-read-issue-panel')
  await expect(manual).toBeVisible()
  console.log('ROLL_AFTER_OPEN', await page.evaluate(() => {
    const el = document.activeElement as HTMLElement | null
    return el ? `${el.tagName}|${el.getAttribute('data-testid')}|${el.textContent?.slice(0, 40)}` : 'none'
  }))
  await manual.getByRole('button', { name: 'Cancel reading' }).click()
  await expect(manual).toHaveCount(0)
  console.log('ROLL_AFTER_CLOSE', await page.evaluate(() => {
    const el = document.activeElement as HTMLElement | null
    return el ? `${el.tagName}|${el.getAttribute('data-testid')}|${el.textContent?.slice(0, 40)}` : 'none'
  }))
})
