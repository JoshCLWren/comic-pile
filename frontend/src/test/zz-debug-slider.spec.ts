import { expect } from '@playwright/test'
import { test } from './fixtures'
import { createThread, waitForQueueReady, SELECTORS } from './helpers'

test('debug queue panel screenshots', async ({ authenticatedPage }) => {
  const page = authenticatedPage
  await createThread(page, { title: 'Debug Slider', issues_remaining: 2, total_issues: 2 })

  for (const size of [{ width: 1280, height: 900 }, { width: 390, height: 844 }]) {
    await page.setViewportSize(size)
    await page.goto('/queue', { waitUntil: 'domcontentloaded' })
    await waitForQueueReady(page)
    const row = page.locator(SELECTORS.threadList.threadItem).filter({ hasText: 'Debug Slider' })
    await row.getByRole('button', { name: 'Read & Rate', exact: true }).click()
    const panel = page.getByTestId('direct-read-issue-panel')
    await expect(panel).toBeVisible()
    await panel.scrollIntoViewIfNeeded()
    await page.waitForTimeout(300)
    await page.screenshot({ path: `/tmp/queue-panel-${size.width}.png` })
  }
})
